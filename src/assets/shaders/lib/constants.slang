static const int  CHUNK_SIZE        = 32;
static const uint CHUNK_VOXEL_COUNT = 32 * 32 * 32;

static const int3 BRICK_SIZE             = int3(4, 2, 4);
static const int3 BRICK_SIZE_LOG2        = int3(2, 1, 2);
static const uint VOXELS_PER_BRICK       = 32;
static const int3 BRICKS_PER_CHUNK_AXIS  = int3(8, 16, 8);
static const uint BRICKS_PER_CHUNK       = 1024;

static const int3 BRICKS_PER_COARSE_CELL      = int3(2, 4, 2);
static const uint COARSE_CELLS_PER_CHUNK      = 64;
static const uint COARSE_WORDS_PER_CHUNK      = 2;
static const uint SUBDIVISION_WORDS_PER_CHUNK = 64;

// Pool de ocupação por chunk:
//   [0..1024)    = 1 word de ocupação por brick
//   [1024..1026) = 64 bits de coarse cells
//   [1026..1090) = 2 bits de subdivisão por brick
//   [1090..2114) = 1 word de solidez por brick
//   [2114..3138) = 1 word de opacidade por brick
//   [3138..3170) = 1 bit por brick: candidato a interseção de raio (heavy ou VMESH && !FULL_CUBE)
static const uint SUBDIVISION_WORD_BASE       = BRICKS_PER_CHUNK + COARSE_WORDS_PER_CHUNK;
static const uint SOLID_WORD_BASE             = SUBDIVISION_WORD_BASE + SUBDIVISION_WORDS_PER_CHUNK;
static const uint OPAQUE_WORD_BASE            = SOLID_WORD_BASE + BRICKS_PER_CHUNK;
static const uint HEAVY_BRICK_WORDS_PER_CHUNK = 32;
static const uint HEAVY_BRICK_WORD_BASE       = OPAQUE_WORD_BASE + BRICKS_PER_CHUNK;
static const uint OCCUPANCY_WORDS_PER_CHUNK   = 3 * BRICKS_PER_CHUNK + COARSE_WORDS_PER_CHUNK
                                              + SUBDIVISION_WORDS_PER_CHUNK + HEAVY_BRICK_WORDS_PER_CHUNK;

static const uint MATERIAL_PLANE_COUNT_MAXIMUM = 8;
static const uint MATERIAL_WORDS_PER_CHUNK     = MATERIAL_PLANE_COUNT_MAXIMUM * BRICKS_PER_CHUNK;
static const uint PALETTE_SIZE_MAXIMUM         = 256;
static const uint BLOCK_PRESENCE_WORDS         = 2048;
static const uint PACK_THREADS                 = 128;
static const uint PRESENCE_WORDS_PER_THREAD    = BLOCK_PRESENCE_WORDS / PACK_THREADS;
static const uint MIRROR_EXPORT_VOXELS_PER_GROUP = 1024;

static const uint CHUNK_FLAG_EMPTY            = 1;
static const uint CHUNK_FLAG_PALETTE_OVERFLOW = 2;

// Grade coarse 8³ x-contígua: x|z<<3|y<<6
static const int  COARSE_GRID_SIZE                = 8;
static const uint COARSE_CELL_COUNT               = 512;
static const uint COARSE_OCCUPANCY_WORDS_PER_SLOT = 16;
static const uint COARSE_VOXEL_SCALE              = 4;
static const uint COARSE_CUTOUT_MIN_VOXELS        = 6;
static const int  COARSE_REGION_SIZE              = 2;
static const uint COARSE_REGIONS_PER_CHUNK        = 64;
static const uint COARSE_WORK_ITEM_CAPACITY_LIMIT = 524288;
static const uint COARSE_WORK_QUEUE_STATE_WORDS   = 8;
// Item coarse (u32): bits 0..15 = visible_index | bits 16..21 = região 2³ (0..63)
//                    | bits 22..23 = flags de transição | bits 24..31 = 0
static const uint COARSE_ITEM_VISIBLE_MASK     = 0xFFFFu;
static const uint COARSE_ITEM_REGION_SHIFT     = 16u;
static const uint COARSE_ITEM_REGION_MASK      = 0x3Fu;
static const uint COARSE_ITEM_TRANSITION_SHIFT = 22u;
static const uint COARSE_ITEM_TRANSITION_MASK  = 0x3u;

static const uint MESH_VERTEX_MAXIMUM   = 256;
static const uint MESH_TRIANGLE_MAXIMUM = 192;

static const uint GEOMETRY_LIST_COUNT_WORD       = 0u;
static const uint GEOMETRY_LIST_OVERFLOW_WORD    = 1u;
static const uint GEOMETRY_LIST_FIRST_PHASE_WORD = 2u;
static const uint GEOMETRY_LIST_DISPATCH_WORD    = 3u;
static const uint GEOMETRY_LIST_DRAW_COUNT_WORD  = 6u;
static const uint GEOMETRY_LIST_STATE_WORDS      = 8u;
static const uint GEOMETRY_LIST_PHASES           = 2u;
static const uint GEOMETRY_LIST_DRAW_MAXIMUM     = 256u;
static const uint GEOMETRY_LIST_COMMAND_WORDS    = 5u;
static const uint GEOMETRY_LIST_QUADS_PER_DRAW   = 16384u;
static const uint GEOMETRY_LIST_GROUPS_PER_ROW   = 256u;

static const uint SHAPE_VERTICES_PER_QUAD   = 6u;
static const uint SHAPE_QUAD_CORNERS[6]     = { 0u, 1u, 2u, 0u, 2u, 3u };
static const uint SUBVOXEL_BOX_VERTICES     = 36u;
static const uint SUBVOXEL_DRAW_WORD        = 16u;
static const uint PARTICLE_DRAW_WORD        = 4u;
static const uint FLUID_DROPLET_DRAW_WORD   = 8u;

static const uint TERRAIN_FACE_CAPACITY     = 4194304u;
static const uint COARSE_FACE_CAPACITY      = 1048576u;
static const uint HEAVY_TRIANGLE_CAPACITY   = 2097152u;
static const uint MOB_TRIANGLE_CAPACITY     = 2097152u;
static const uint FLUID_FACE_CAPACITY       = 524288u;
static const uint MACRO_WATER_QUAD_CAPACITY = 327680u;
static const uint RIVER_FALL_QUAD_CAPACITY  = 327680u;

static const uint MAX_TEMPLATE_VERTICES         = 32;
static const uint MAX_TEMPLATE_TRIANGLES        = 24;
static const uint TEMPLATE_FLAG_HAS_FLUSH_FACES = 1;
static const uint TEMPLATE_FLAG_HEAVY           = 2;
static const uint TEMPLATE_FLAG_FULL_CUBE       = 4;
static const uint TEMPLATE_FLAG_VMESH           = 8;
static const uint TEMPLATE_FLAG_SPARSE_PRESENT  = 16;
static const uint CULL_FACE_NEVER               = 7;
static const uint CULL_MASK_NEVER_BIT           = 0x40u; // bits 0..5 = faces; bit 6 = nunca cull

// Grade sparse 32³ por template — índice linear x-contíguo: x + 32*(z + 32*y)
static const uint SPARSE_GRID_SIZE     = 32;
static const uint SPARSE_BITMASK_WORDS = 1024;
static const uint SPARSE_PALETTE_MAX   = 256;
static const uint SPARSE_CELL_COUNT    = 32768;

static const uint HEAVY_MESHLET_MAX_VERTICES  = 64;
static const uint HEAVY_MESHLET_MAX_TRIANGLES = 126;
static const uint HEAVY_QUEUE_CAPACITY        = 131072;
static const uint HEAVY_DISPATCH_STRIDE_X     = 32768;

static const uint BLOCK_DEFINITION_FLAG_TRANSPARENT           = 1;
static const uint BLOCK_DEFINITION_FLAG_NON_SOLID             = 2;
static const uint BLOCK_DEFINITION_FLAG_CAST_SHADOWS          = 4;
static const uint BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER = 8;
static const uint BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL      = 16;
static const uint BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES   = 32;
static const uint BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK      = 64;
static const uint BLOCK_DEFINITION_FLAG_TRANSLUCENT          = 128;
static const uint BLOCK_DEFINITION_FLAG_SUBVOXEL             = 512u;
static const uint BLOCK_DEFINITION_FLAG_FOLIAGE_TUFTS        = 1024u;
static const uint BLOCK_DEFINITION_FLAG_FOLIAGE_SCATTER      = 2048u;
static const uint BLOCK_DEFINITION_FLAG_FOLIAGE_SOFT_LIGHT   = 4096u;
static const uint TRANSITION_FACE_SHIFT              = 16u;
static const uint TRANSITION_COARSE_MESH_BIT         = 1u << 19u;
static const uint TRANSITION_FOLIAGE_SHADE_SHIFT     = 20u;
static const uint NO_TEMPLATE_UV_OFFSET              = 0xFFFFFFFFu;

static const uint SUBVOXEL_GRID_DIMENSION              = 16u;
static const uint SUBVOXEL_OCCUPANCY_WORDS             = 128u;
static const uint SUBVOXEL_CELL_COUNT                  = 4096u;
static const uint SUBVOXEL_ALPHA_WORDS                 = 512u;
static const uint SUBVOXEL_ALPHA_OPAQUE                = 15u;
static const uint SUBVOXEL_HEADER_FLAG_HAS_OPAQUE      = 1u << 24u;
static const uint SUBVOXEL_HEADER_FLAG_HAS_TRANSLUCENT = 1u << 25u;
static const uint SUBVOXEL_HASH_EMPTY_SLOT             = 0xFFFFFFFFu;
static const uint SUBVOXEL_DDA_MAX_STEPS               = 48u;

static const uint LIGHT_EMITTER_CAPACITY                    = 256;
static const uint CHUNK_EMITTER_MASK_WORDS_PER_SLOT         = 33;
static const uint LIGHT_TYPE_POINT                          = 0;
static const uint LIGHT_TYPE_SPOT                           = 1;
static const uint LIGHT_TYPE_DIRECTIONAL                    = 2;
static const uint LIGHT_TYPE_AURA                           = 3;
static const uint LIGHT_FLAG_CAST_SHADOWS                   = 1u << 4u;
static const uint LIGHT_FLAG_LOCAL_ROTATION                 = 1u << 5u;
static const uint LIGHT_FLAG_FLICKER                        = 1u << 6u;
static const uint LIGHT_FLAG_AURA_BOX                       = 1u << 7u;
static const int  ENTITY_LIGHT_GRID_DIM_X                   = 64;
static const int  ENTITY_LIGHT_GRID_DIM_Y                   = 32;
static const int  ENTITY_LIGHT_GRID_DIM_Z                   = 64;
static const int  ENTITY_LIGHT_GRID_CELL_SIZE               = 8;
static const uint ENTITY_LIGHT_GRID_CELL_COUNT              = 131072;
static const uint MAX_ENTITY_LIGHT_GRID_INDICES             = 1048576;
static const uint MAX_LIGHTS_PER_GRID_CELL                  = 256;
static const uint LIGHT_ID_TABLE_CAPACITY                   = 65536;
static const uint MAX_DYNAMIC_ENTITY_LIGHTS                 = 1024;
static const uint LIGHT_STATE_WORDS_PER_FRAME               = 16;
// bits 0..4 = entity_light (enabled, direct_restir, legacy_block_light, di_history_valid, di_ping_pong) | bits 5..13 = render_features (lit, sun_shadows, entity_shadows, voxel_ao, direct_grid, gi_bounce_shadows, gi_surface_cache, sc_filter_nearest, sky_exposure)
static const uint ENTITY_LIGHT_GLOBAL_FLAG_ENABLED            = 1u << 0u;
static const uint ENTITY_LIGHT_GLOBAL_FLAG_DIRECT_RESTIR      = 1u << 1u;
static const uint ENTITY_LIGHT_GLOBAL_FLAG_LEGACY_BLOCK_LIGHT = 1u << 2u;
static const uint ENTITY_LIGHT_GLOBAL_FLAG_DI_HISTORY_VALID   = 1u << 3u;
static const uint ENTITY_LIGHT_GLOBAL_FLAG_DI_PING_PONG       = 1u << 4u;
static const uint RENDER_FLAG_LIT                             = 1u << 5u;
static const uint RENDER_FLAG_SUN_SHADOWS                     = 1u << 6u;
static const uint RENDER_FLAG_ENTITY_SHADOWS                  = 1u << 7u;
static const uint RENDER_FLAG_VOXEL_AO                        = 1u << 8u;
static const uint RENDER_FLAG_DIRECT_GRID                     = 1u << 9u;
static const uint RENDER_FLAG_GI_BOUNCE_SHADOWS               = 1u << 10u;
static const uint RENDER_FLAG_GI_SURFACE_CACHE                = 1u << 11u;
static const uint RENDER_FLAG_SC_FILTER_NEAREST               = 1u << 12u;
static const uint RENDER_FLAG_SKY_EXPOSURE                    = 1u << 13u;
static const uint GRID_DIRECT_MAX_LIGHTS_PER_CELL             = 16u;

static const int3 SKY_EXPOSURE_DIMENSIONS  = int3(256, 128, 256);
static const int  SKY_EXPOSURE_GROUP_SHIFT = 3;

static const uint SURFACE_CACHE_BUCKET_COUNT      = 32768u;
static const uint SURFACE_CACHE_BUCKET_WAYS       = 8u;
static const uint SURFACE_CACHE_HASH_CAPACITY     = 262144u;
static const uint SURFACE_CACHE_TILE_CAPACITY     = 262144u;
static const uint SURFACE_CACHE_POOL_4X4_CAPACITY = 65536u;
static const uint SURFACE_CACHE_POOL_1X1_CAPACITY = 196608u;
static const uint SURFACE_CACHE_LUXELS_PER_4X4    = 16u;
static const uint SURFACE_CACHE_MAX_DIRTY_SPHERES = 32u;
static const uint SURFACE_CACHE_TILE_INVALID      = 0xFFFFFFFFu;
static const uint SURFACE_CACHE_COUNTERS_WORDS    = 32u;

// bits 0..11 = camada | bits 12..17 = quadros - 1 | bits 18..28 = duracao em 10 ms | bit 29 = vai e volta | bit 30 = mistura
static const uint  TEXTURE_FACE_LAYER_MASK            = 0xFFFu;
static const uint  TEXTURE_FACE_FRAME_COUNT_SHIFT     = 12u;
static const uint  TEXTURE_FACE_FRAME_COUNT_MASK      = 0x3Fu;
static const uint  TEXTURE_FACE_DURATION_SHIFT        = 18u;
static const uint  TEXTURE_FACE_DURATION_MASK         = 0x7FFu;
static const uint  TEXTURE_FACE_PING_PONG_BIT         = 0x20000000u;
static const uint  TEXTURE_FACE_BLEND_BIT             = 0x40000000u;
static const float TEXTURE_ANIMATION_UNITS_PER_SECOND = 100.0;

static const int   BIOME_MAP_SIZE             = 512;
static const int   BIOME_MAP_TILE_SHIFT       = 4;
static const int   BIOME_MAP_TILES_PER_AXIS   = 32;
static const float BIOME_MAP_BLOCKS_PER_TEXEL = 4.0;
static const float BIOME_TONE_SCALE           = 2.0;
static const uint  BIOME_TINT_KIND_GRASS      = 1u;
static const uint  BIOME_TINT_KIND_FOLIAGE    = 2u;
static const uint  BIOME_TINT_FACE_SHIFT      = 8u;
// bits 0..1 = faces x | bits 4..5 = faces z
static const uint BIOME_TINT_SIDE_FACES = 0x33u;

static const int   CLOUD_MAP_SIZE       = 256;
static const float CLOUD_CELL_WIDTH     = 12.0;
static const float CLOUD_CELL_HEIGHT    = 4.0;
static const uint  CLOUD_MAX_STEPS      = 48u;
static const float CLOUD_MODE_DRAWN     = 0.5;
static const float CLOUD_MODE_SHADOWS   = 1.5;
static const float SUBMERGED_MINIMUM_SURFACE_HEIGHT = 4.0;
static const float SUBMERGED_RAY_DEPTH = 0.01;

static const uint NEIGHBOR_SLOT_INVALID = 0xFFFFFFFFu;
static const uint GRID_SLOT_INVALID     = 0xFFFFu;

static const uint WORK_ITEM_CAPACITY_LIMIT     = 1048576;
static const uint WORK_QUEUE_STATE_WORDS       = 8;
static const uint WORK_QUEUE_APPEND_COUNT_WORD = 0;
static const uint WORK_QUEUE_OVERFLOW_WORD     = 1;
static const uint WORK_QUEUE_INDIRECT_X_WORD   = 2;

static const uint MAX_EDITS_PER_FLUSH           = 4096;
static const uint MAX_EDIT_JOBS_PER_FLUSH       = 256;
static const uint MAX_EDITS_PER_CHUNK_PER_FLUSH = 1024;
static const uint STAMP_VOXEL_INDEX_MASK        = 0x7FFFu;
static const uint COARSE_STAMP_CELL_INDEX_MASK  = 0x1FFu;
// Palavra do stamp coarse: bits 0..8 = célula | bit 9 = só escreve em célula vazia | bits 16..31 = bloco
static const uint COARSE_STAMP_ONLY_EMPTY_BIT   = 0x200u;

static const uint EDIT_HASH_CAPACITY                = 512;
static const uint EDIT_HASH_EMPTY                   = 0xFFFFFFFFu;
static const uint EDIT_HASH_TOMBSTONE               = 0xFFFFFFFEu;
static const uint EDIT_REFCLAIMED                   = 0x80000000u;
static const uint EDIT_SLOT_NOOP                    = 0xFFFFFFFFu;
static const uint EDIT_SLOT_REJECTED                = 0xFFFFFFFEu;
static const uint EDIT_COUNTED_FLAG                 = 0x80000000u; // bit alto: refcount já contado na Fase 1
static const uint EDIT_RESULT_APPLIED               = 0;
static const uint EDIT_RESULT_NOOP                  = 1;
static const uint EDIT_RESULT_REJECTED_PALETTE_FULL = 2;
static const uint EDIT_RESULT_REJECTED_OVERFLOW     = 3;
static const uint EDIT_RESULT_CODE_MASK             = 0xFFFFu;
static const uint EDIT_RESULT_FLAG_CHUNK_EMPTY      = 1u << 16u;
static const uint CHUNK_GEN_FLAG_CLEAR_EMPTY        = 1u;
static const uint COARSE_SOURCE_EMPTY_SLOT          = 0xFFFFFFFEu;
static const uint COARSE_SOURCE_EDITED_WORLDGEN     = 0xFFFFFFFDu;
static const uint COARSE_EDIT_MASK_WORDS_PER_JOB    = 1024u;
static const uint COARSE_EDIT_MASK_WORD_BASE        = 131072u;

static const uint HIZ_MAX_MIP_LEVELS           = 16u;
static const uint HIZ_REJECTED_STATE_WORDS     = 8u;
static const uint HIZ_FLAG_VALID               = 1u;
static const uint HIZ_FLAG_USE_MINMAX_SAMPLER  = 2u;
static const uint HIZ_REJECTED_INDIRECT_X_WORD = 2u;
static const uint HIZ_P2_INDIRECT_X_WORD       = 5u;

static const int3 FACE_NORMALS[6] = {
    int3(1, 0, 0), int3(-1, 0, 0),
    int3(0, 1, 0), int3(0, -1, 0),
    int3(0, 0, 1), int3(0, 0, -1)
};

static const uint ROTATED_FACE[24] = {
    0, 1, 2, 3, 4, 5,
    5, 4, 2, 3, 0, 1,
    1, 0, 2, 3, 5, 4,
    4, 5, 2, 3, 1, 0,
};

static const uint RT_FLAG_GI_REDUCED = 1u << 5u;

static const uint   WIND_MAX_SOURCES         = 64u;
static const int3   WIND_GRID_SIZE           = int3(64, 32, 64);
static const int    WIND_CELL_BLOCKS         = 2;
static const float  WIND_FIELD_LIMIT         = 2.0;
static const float  WIND_EDGE_FADE_BLOCKS    = 16.0;
static const int    WIND_GUST_LATTICE_MASK   = 255;
static const float  WIND_GUST_CELL_WIDE      = 24.0;
static const float  WIND_GUST_CELL_NARROW    = 8.0;
static const float  WIND_GUST_WEIGHT_WIDE    = 0.7;
static const float  WIND_GUST_WEIGHT_NARROW  = 0.3;
static const float  WIND_ALTITUDE_GAIN       = 0.5;
static const float  WIND_SOURCE_SPREAD       = 0.5;
static const uint   WIND_STYLE_NONE          = 0u;
static const uint   WIND_STYLE_BLADE         = 1u;
static const uint   WIND_STYLE_SHIFT         = 2u;
static const uint   WIND_STRENGTH_SHIFT      = 4u;
static const float  WIND_SWAY_BLADE_REACH    = 0.22;
static const float  WIND_SWAY_LEAF_REACH     = 0.06;
static const float  WIND_SWAY_FULL_SPEED     = 18.0;
static const float  WIND_SWAY_RATE           = 2.3;
static const float3 WIND_SWAY_PHASE          = float3(0.61, 0.23, 0.47);
static const float  WIND_SWAY_FADE_START     = 40.0;
static const float  WIND_SWAY_FADE_END       = 60.0;
static const float  WIND_WAVE_CALM           = 0.004;
static const float  WIND_WAVE_ROUGH          = 0.032;
static const float3 WIND_WAVE_VECTORS[4] = {
    float3(0.45, 0.31, 1.40),
    float3(-0.52, 0.68, 1.85),
    float3(-0.38, -0.44, 1.30),
    float3(0.71, -0.58, 2.10),
};
