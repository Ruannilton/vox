
// ----------------------------------------------------------------------------
// Constantes globais
// ----------------------------------------------------------------------------
static const int  CHUNK_SIZE        = 32;
static const uint CHUNK_VOXEL_COUNT = 32 * 32 * 32;

static const int3 BRICK_SIZE            = int3(4, 2, 4);
static const uint VOXELS_PER_BRICK      = 32;
static const int3 BRICKS_PER_CHUNK_AXIS = int3(8, 16, 8);
static const uint BRICKS_PER_CHUNK      = 1024;

static const int3 BRICKS_PER_COARSE_CELL = int3(2, 4, 2);
static const uint COARSE_CELLS_PER_CHUNK = 64; // 4 x 4 x 4 células (8/2, 16/4, 8/4)
static const uint COARSE_WORDS_PER_CHUNK = 2;
// CAMINHO B: 2 bits de subdivisão por brick = 64 words por chunk.
static const uint SUBDIVISION_WORDS_PER_CHUNK = 64;
// Layout do pool de ocupação por chunk (VS-23/T0.1: +1024 words de opacidade):
//   [0..1024)    = 1 word de ocupação por brick
//   [1024..1026) = 64 bits de coarse cells
//   [1026..1090) = 2 bits de subdivisão por brick (caminho B)
//   [1090..2114) = 1 word de solidez por brick (subset da ocupação)
//   [2114..3138) = 1 word de opacidade por brick (opaco = !NON_SOLID && !TRANSPARENT)
// Layout do pool de ocupação (por chunk):
//   [0..1024)    = 1 word de ocupação por brick
//   [1024..1026) = 64 bits de coarse cells
//   [1026..1090) = 2 bits de subdivisão por brick
//   [1090..2114) = 1 word de solidez por brick
//   [2114..3138) = 1 word de opacidade por brick
//   [3138..3170) = 1 bit por brick: candidato a interseção de raio
//                  (heavy, ou template leve VMESH && !FULL_CUBE && triangle_count > 0)
//                  — consumido por heavy.slang (fila heavy do primário filtra por HEAVY)
//                  e pelo DDA de lighting.slang/rt.slang (VS-24)
static const uint HEAVY_BRICK_WORDS_PER_CHUNK = 32;
static const uint HEAVY_BRICK_WORD_BASE       = OPAQUE_WORD_BASE + BRICKS_PER_CHUNK; // 3138
static const uint OCCUPANCY_WORDS_PER_CHUNK   = 3 * BRICKS_PER_CHUNK + COARSE_WORDS_PER_CHUNK
                                              + SUBDIVISION_WORDS_PER_CHUNK + HEAVY_BRICK_WORDS_PER_CHUNK; // 3170
static const uint SUBDIVISION_WORD_BASE     = BRICKS_PER_CHUNK + COARSE_WORDS_PER_CHUNK; // 1026
static const uint SOLID_WORD_BASE           = SUBDIVISION_WORD_BASE + SUBDIVISION_WORDS_PER_CHUNK; // 1090
static const uint OPAQUE_WORD_BASE          = SOLID_WORD_BASE + BRICKS_PER_CHUNK; // 2114

// Paleta: 8 planos, 256 entradas — slot 0 é SEMPRE ar (invariante do B3).
static const uint MATERIAL_PLANE_COUNT_MAXIMUM = 8;
static const uint MATERIAL_WORDS_PER_CHUNK     = MATERIAL_PLANE_COUNT_MAXIMUM * BRICKS_PER_CHUNK;
static const uint PALETTE_SIZE_MAXIMUM         = 256;
static const uint BLOCK_PRESENCE_WORDS         = 2048;
static const uint PACK_THREADS                 = 128;
static const uint PRESENCE_WORDS_PER_THREAD    = BLOCK_PRESENCE_WORDS / PACK_THREADS;
static const uint SPECIAL_RECORDS_PER_CHUNK    = 256;

static const uint CHUNK_FLAG_EMPTY            = 1;
static const uint CHUNK_FLAG_PALETTE_OVERFLOW = 2;

// ----------------------------------------------------------------------------
// VS-27 (ADR-LOD1): LOD coarse 8³ por chunk — grade x-contígua x|z<<3|y<<6,
// separada do mirror y-contíguo e do scratch full. Célula = 4³ voxels.
// ----------------------------------------------------------------------------
static const int  COARSE_GRID_SIZE               = 8;
static const uint COARSE_CELL_COUNT              = 512;  // 8³
static const uint COARSE_OCCUPANCY_WORDS_PER_SLOT = 16;  // 512 bits
static const uint COARSE_VOXEL_SCALE             = 4;    // voxels full por célula
static const int  COARSE_REGION_SIZE             = 2;    // região 2³ para o greedy (F2)
static const uint COARSE_REGIONS_PER_CHUNK       = 64;   // 4³ regiões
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

// CAMINHO B: limites do contrato de carga de templates.
static const uint MAX_TEMPLATE_VERTICES  = 32; // por voxel; subdivisão x4 => 8*32 = 256
static const uint MAX_TEMPLATE_TRIANGLES = 24; // pior-caso por voxel; x4 => 8*24 = 192
static const uint TEMPLATE_FLAG_HAS_FLUSH_FACES = 1;
static const uint TEMPLATE_FLAG_HEAVY           = 2;
static const uint TEMPLATE_FLAG_FULL_CUBE       = 4;
static const uint TEMPLATE_FLAG_VMESH           = 8;
static const uint TEMPLATE_FLAG_SPARSE_PRESENT  = 16; // v3: seção sparse voxel 32³ (VS-26/ADR-PT2)
static const uint CULL_FACE_NEVER = 7; // triângulo nunca culpado (interior/diagonal)
static const uint CULL_MASK_NEVER_BIT           = 0x40u; // bits 0..5 = faces; bit 6 = nunca cull

// VS-26: grade sparse 32³ por template — bitmask 1.024 words, paleta 256 RGBA8,
// índices de cor u8 por célula; índice linear x-contíguo x + 32*(z + 32*y).
static const uint SPARSE_GRID_SIZE      = 32;
static const uint SPARSE_BITMASK_WORDS  = 1024;  // 32³ / 32
static const uint SPARSE_PALETTE_MAX    = 256;
static const uint SPARSE_CELL_COUNT     = 32768; // 32³

// Limites por meshlet pesado
static const uint HEAVY_MESHLET_MAX_VERTICES  = 64;
static const uint HEAVY_MESHLET_MAX_TRIANGLES = 126;
static const uint HEAVY_QUEUE_CAPACITY        = 16384;

static const uint BLOCK_DEFINITION_FLAG_TRANSPARENT = 1;

static const uint BLOCK_DEFINITION_FLAG_NON_SOLID = 2;
static const uint NO_TEMPLATE_UV_OFFSET = 0xFFFFFFFFu;

static const uint NEIGHBOR_SLOT_INVALID       = 0xFFFFFFFFu;


static const uint WORK_QUEUE_STATE_WORDS       = 8;
static const uint WORK_QUEUE_APPEND_COUNT_WORD = 0;
static const uint WORK_QUEUE_OVERFLOW_WORD     = 1;
static const uint WORK_QUEUE_INDIRECT_X_WORD   = 2;

static const uint MAX_EDITS_PER_FLUSH            = 4096; // edições por flush (16 KiB no ring)
static const uint MAX_EDIT_JOBS_PER_FLUSH        = 256;  // chunks tocados por flush
static const uint MAX_EDITS_PER_CHUNK_PER_FLUSH  = 1024; // teto por workgroup

static const uint EDIT_HASH_CAPACITY = 512;              // 2x a paleta: load factor <= 0,5
static const uint EDIT_HASH_EMPTY     = 0xFFFFFFFFu;
static const uint EDIT_HASH_TOMBSTONE = 0xFFFFFFFEu;
static const uint EDIT_REFCLAIMED     = 0x80000000u; // refcount em fluxo (alocação reivindicou, ainda publicando)
// Sentinelas de shared_edit_new_slot (nunca colidem com índices 0..255).
static const uint EDIT_SLOT_NOOP     = 0xFFFFFFFFu;
static const uint EDIT_SLOT_REJECTED = 0xFFFFFFFEu;
static const uint EDIT_COUNTED_FLAG  = 0x80000000u; // bit alto: refcount já saiu contado da Fase 1
// Códigos escritos em edit_results (a CPU lê o ring 2 frames depois).
static const uint EDIT_RESULT_APPLIED               = 0;
static const uint EDIT_RESULT_NOOP                  = 1;
static const uint EDIT_RESULT_REJECTED_PALETTE_FULL = 2;
static const uint EDIT_RESULT_REJECTED_OVERFLOW     = 3;

// ----------------------------------------------------------------------------
// Estruturas (espelhadas em src/engine — std430)
// ----------------------------------------------------------------------------
struct ChunkGenerationJob {
    int3 chunk_world_origin;
    uint storage_slot_index;
    int  mirror_ring_slot;
    uint _padding[3]; // 32 B totais (múltiplo de 16) — casar com o Odin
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

// 32 B, espelha SparseVoxelHeader do .vmesh v3 (VS-26)
struct SparseVoxelHeader {
    uint grid_dimension; // 32
    uint source_size_x;  // dimensões Y-up do modelo antes do downsample
    uint source_size_y;
    uint source_size_z;
    uint palette_count;  // 1..256
    uint occupied_count; // 1..32768
    uint reserved_0;
    uint reserved_1;
}

// 32 B std430, espelha SparseTemplateDescriptor do Odin (VS-26) — um por mesh_template.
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
    uint   mesh_template_index; // 0
    uint   pbr_texture_index;   // 4
    uint   flags;               // 8
    uint   albedo_faces[6];     // 12..36
    uint   rotation;            // 36
    uint   padding_2;           // 40
    uint   padding_3;           // 44
    float3 emission_color;      // 48..60 (offset múltiplo de 16)
    float  base_roughness;      // 60
    float  base_metallic;       // 64
    uint   padding_4;           // 68
    uint   padding_5;           // 72
    uint   padding_6;           // 76
};

struct MeshTemplate {
    uint vertex_offset;   // no pool template_vertices
    uint vertex_count;    // pesado: 0
    uint triangle_offset; // no pool template_triangles
    uint triangle_count;  // pesado: 0 (o caminho de brick ignora)
    uint worst_case_tris; // pesado: 0
    uint flags;           // HAS_FLUSH_FACES | HEAVY | FULL_CUBE | VMESH
    uint uv_offset;
    uint heavy_index;     // índice em heavy_templates (LOD 0), válido se HEAVY
}


struct BiomeGlobals {
    float2 offset_mundial;        // 0..8 (float2 alinhado a 8)
    uint   semente;               // 8
    uint   num_biomas;            // 12
    uint   num_camadas_total;     // 16
    float  forca_distorcao;       // 20
    float  limiar_transicao;      // 24
    float  frequencia_temperatura;// 28
    float  frequencia_umidade;    // 32
    uint   _padding[3];           // 36..48 (stride múltiplo de 16)
};

struct BiomeDefinition {
    float2 centro_climatico;      // 0..8 (T, H)
    float  altura_base;           // 8
    uint   bloco_superficie;      // 12
    uint   bloco_subsuperficie;   // 16
    uint   bloco_profundo;        // 20
    uint   profundidade_subsuperficie; // 24
    uint   layer_start;           // 28
    uint   layer_count;           // 32
    uint   flags;                 // 36
    uint   _padding[2];           // 40..48 (stride múltiplo de 16)
};

struct BiomeNoiseLayer {
    float amplitude;              // 0
    float frequencia;             // 4
    uint  oitavas;                // 8
    uint  tipo;                   // 12
    uint  operacao;               // 16
    uint  _padding[3];            // 20..32 (stride múltiplo de 16)
};

struct PushConstants {
    column_major float4x4 view_projection_matrix;
    float3 camera_position;
    uint   visible_chunk_offset;
    uint   batch_job_offset;
    uint   edit_job_offset;
    uint   visible_chunk_capacity; // VS-08 (REQ-CFG-06): 88 -> 92 B
};

struct VisibleChunk {
    int3 chunk_world_origin;
    uint storage_slot_index;
    uint neighbor_slots[6]; // ordem: +X,-X,+Y,-Y,+Z,-Z (mesma de FACE_NORMALS)
    uint transition_flags;  // VS-27/T3.1: bits 0..1 = modo dither (0 inativo, 1 saindo, 2 entrando); demais = 0
    uint transition_param;  // peso do dither 0..255; 0 fora de transição
}

// VS-27: header coarse por slot (16 B) — sem paleta B3/planos/mirror.
struct CoarseChunkHeader {
    uint flags;           // CHUNK_FLAG_EMPTY quando nenhuma célula ocupada
    uint occupied_count;  // células ocupadas (0..512)
    uint revision;        // revisão E1 agregada (F3); 0 = worldgen puro
    uint reserved;
}

// VS-27: espelha VisibleChunk (48 B); flags/transição nos 2 words finais.
struct VisibleCoarseChunk {
    int3 chunk_world_origin;
    uint storage_slot_index;
    uint neighbor_slots[6]; // ordem: +X,-X,+Y,-Y,+Z,-Z; ausente = NEIGHBOR_SLOT_INVALID
    uint transition_flags;  // bits 0..1 = estado de transição (F3); demais = 0
    uint transition_param;  // peso/parâmetro do dither (F3); 0 fora de transição
}

// VS-27: job de geração coarse (32 B).
struct CoarseGenerationJob {
    int3 chunk_world_origin;
    uint storage_slot_index;
    uint revision;
    uint generation;
    uint source_full_slot; // slot full de origem (regeneração E1) ou 0xFFFFFFFF = worldgen
    uint reserved;
};

struct EditChunkJob {
    uint storage_slot_index;
    uint first_edit;
    uint edit_count; // <= MAX_EDITS_PER_CHUNK_PER_FLUSH
    uint _padding;
};


struct LightJob {
    int3 chunk_world_origin;
    uint storage_slot_index;
};

struct MeshVertex {
    float4 clip_position  : SV_Position;
    float3 world_position : WORLD_POSITION;
    uint   block_id       : BLENDINDICES;
    float2 uv             : TEXCOORD0;
    uint   color          : COLOR0;
    uint   transition     : TEXCOORD1; // VS-27/T3.1: bits 0..1 = modo (0/1 sai/2 entra) | bits 8..15 = peso 0..255
};

// 16 B, espelha HeavyTemplate do vox2vmesh v2
struct HeavyTemplate {
    uint  meshlet_base;
    uint  meshlet_count;
    uint  lod_info;       // lo16 = índice do LOD, hi16 = total de LODs
    float lod_error;
};

// 48 B, espelha TemplateMeshlet do vox2vmesh v2
struct TemplateMeshlet {
    uint  vertex_offset;
    uint  vertex_count;
    uint  triangle_offset;
    uint  triangle_count;
    uint  uv_offset;      // NO_TEMPLATE_UV_OFFSET (cor vem de template_colors)
    uint  cull_mask;      // bits 0..5 = faces; bit 6 = nunca cull
    float center_x;
    float center_y;
    float center_z;
    float radius;
    uint  cone_axis_s8;
    float cone_cutoff;
};

// 12 B, item da fila de trabalho pesada
struct HeavyWorkItem {
    uint chunk_voxel;     // visible_index (16 bits) | dense_index (15 bits) << 16
    uint meshlet;         // índice global em template_meshlets
    uint block_id;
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
[[vk::binding(9, 0)]] Sampler2DArray                         block_pbr_textures; // dummy nesta fatia (ADR-B7)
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

// ----------------------------------------------------------------------------
// VS-23 (ADR-L1): iluminação híbrida por ray casting na GPU
// ----------------------------------------------------------------------------
// UBO atualizado por frame (binding 25, dinâmico por frame no host).
struct LightGlobals {
    float4 sun_direction;   // xyz: direção PARA o sol, normalizada
    float4 sun_color;       // rgb
    float4 sky_zenith;      // rgb
    float4 sky_horizon;     // rgb
    int4   grid_min_chunk;  // xyz: coordenada do primeiro chunk do chunk_grid
    int4   grid_dim_chunks; // xyz: dimensões do chunk_grid
    float4 params;          // x: shadow_max_distance, y: ao_strength, z: block_light_strength
    float4 dynamic_light_position_radius[2];
    float4 dynamic_light_color[2];
    uint4  counts;          // x: dynamic_light_count, y: debug_mode (0 normal, 1 sombra, 2 AO, 3 block light)
};
[[vk::binding(25, 0)]] ConstantBuffer<LightGlobals>  light_globals;
// Coordenada de chunk -> slot ou NEIGHBOR_SLOT_INVALID (VS-23/T0.2).
[[vk::binding(26, 0)]] StructuredBuffer<uint>        chunk_grid;
// Volume RGB de block light: uint16 por voxel, 4 bits por canal (VS-23/T3.1).
[[vk::binding(27, 0)]] RWStructuredBuffer<uint16_t> light_pool;
// Jobs de relight do frame, reescrito pela CPU por frame (VS-23/T3.1).
[[vk::binding(28, 0)]] StructuredBuffer<LightJob>    light_jobs;

// Novos bindings para malhas pesadas (.vmesh)
[[vk::binding(29, 0)]] StructuredBuffer<HeavyTemplate>   heavy_templates;
[[vk::binding(30, 0)]] StructuredBuffer<TemplateMeshlet> template_meshlets;
[[vk::binding(31, 0)]] RWStructuredBuffer<uint>          heavy_queue_state;
[[vk::binding(32, 0)]] RWStructuredBuffer<HeavyWorkItem> heavy_queue_items;
[[vk::binding(33, 0)]] StructuredBuffer<uint>            template_colors;

// VS-27 (ADR-LOD1): LOD coarse — bindings novos após 33, sem renumerar 0..33
// e sem exposição ao set 1 de RT.
[[vk::binding(34, 0)]] StructuredBuffer<CoarseGenerationJob> coarse_generation_jobs;
[[vk::binding(35, 0)]] RWStructuredBuffer<uint>              coarse_occupancy_pool;
[[vk::binding(36, 0)]] RWStructuredBuffer<uint16_t>          coarse_material_pool;
[[vk::binding(37, 0)]] RWStructuredBuffer<CoarseChunkHeader> coarse_chunk_headers;
[[vk::binding(38, 0)]] StructuredBuffer<VisibleCoarseChunk>  coarse_visible_chunks;
[[vk::binding(39, 0)]] RWStructuredBuffer<uint>              coarse_work_queue;

// VS-26/T3.1: pools sparse de templates (set 1, somente-leitura; escritos só no upload).
// sparse_color_indices: 4 índices u8 por word (byte baixo = menor índice linear).
[[vk::binding(8, 1)]] StructuredBuffer<SparseTemplateDescriptor> sparse_template_descriptors;
[[vk::binding(9, 1)]] StructuredBuffer<uint>                     sparse_bitmasks;
[[vk::binding(10, 1)]] StructuredBuffer<uint>                    sparse_palettes;
[[vk::binding(11, 1)]] StructuredBuffer<uint>                    sparse_color_indices;

uint work_queue_base_words() {
    return (push_constants.visible_chunk_offset / push_constants.visible_chunk_capacity) *
           (WORK_QUEUE_STATE_WORDS + push_constants.visible_chunk_capacity * BRICKS_PER_CHUNK);
}


float4[6] frustum_planes_from_vp(column_major float4x4 vp) {
    float4 r0 = vp[0]; // clip.x = r0 · p
    float4 r1 = vp[1]; // clip.y = r1 · p
    float4 r2 = vp[2]; // clip.z = r2 · p
    float4 r3 = vp[3]; // clip.w = r3 · p
    float4[6] planes;
    planes[0] = r3 + r0; // left:   x_ndc >= -1
    planes[1] = r3 - r0; // right:  x_ndc <=  1
    planes[2] = r3 + r1; // bottom: y_ndc >= -1
    planes[3] = r3 - r1; // top:    y_ndc <=  1
    planes[4] = r2;      // near:   z_ndc >=  0
    planes[5] = r3 - r2; // far:    z_ndc <=  1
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
    // VS-09 (REQ-WID-01): visible_index 16 bits — layout 16|10|2|2
    return (visible_index & 0xFFFFu) | ((brick_index & 1023u) << 16u) | ((part & 3u) << 26u) | ((subdivision & 3u) << 28u);
}

// ----------------------------------------------------------------------------
// Funções auxiliares de coordenadas
// ----------------------------------------------------------------------------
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
    0, 1, 2, 3, 4, 5,  // r=0: identidade
    5, 4, 2, 3, 0, 1,  // r=1: +X->-Z, -X->+Z, +Z->+X, -Z->-X
    1, 0, 2, 3, 5, 4,  // r=2: 180°
    4, 5, 2, 3, 1, 0,  // r=3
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

// Redirecionamento B2 no nível de brick: resolve (slot, coord local) de um
// brick vizinho entre chunks; falso se o vizinho não tem slot publicado.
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
    // id 0 (AR) nunca é sólido; NON_SOLID marca planta/folhagem.
    return block_id != 0u &&
        (global_block_registry[block_id].flags & BLOCK_DEFINITION_FLAG_NON_SOLID) == 0u;
}

// Solidez pré-calculada no pack/E1: um bit por voxel, sem decodificar paleta.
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

// Convenção r=1: (x,z) -> (z, 1-x).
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

// ----------------------------------------------------------------------------
// VS-23 (ADR-L1): helpers de iluminação (grid global, opacidade, block light)
// ----------------------------------------------------------------------------

// Opaco = bloqueia luz (sombra/AO): nem ar, nem NON_SOLID, nem TRANSPARENT.
bool block_is_opaque(uint block_id) {
    return block_id != 0u &&
        (global_block_registry[block_id].flags &
         (BLOCK_DEFINITION_FLAG_NON_SOLID | BLOCK_DEFINITION_FLAG_TRANSPARENT)) == 0u;
}

uint chunk_slot_at(int3 chunk_coord) {
    int3 rel = chunk_coord - light_globals.grid_min_chunk.xyz;
    int3 dim = light_globals.grid_dim_chunks.xyz;
    if (any(rel < 0) || any(rel >= dim)) return NEIGHBOR_SLOT_INVALID;
    return chunk_grid[uint(rel.x) + uint(dim.x) * (uint(rel.z) + uint(dim.z) * uint(rel.y))];
}

// Máscara de opacidade de um voxel mundial; fora do grid = aberto.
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
// bits 12..15 reservados (skylight fica fora de escopo na VS-23).
uint  pack_block_light(uint3 c)        { return c.x | (c.y << 4u) | (c.z << 8u); }

uint3 block_light_at_world(int3 w) {
    uint slot = chunk_slot_at(w >> 5);
    if (slot == NEIGHBOR_SLOT_INVALID) return uint3(0);
    return unpack_block_light(uint(light_pool[light_index(slot, w & 31)]));
}

uint read_block_identifier_fast(uint slot, int3 coord) {
    uint plane_count  = chunk_headers[slot].plane_count;
    uint palette_size = chunk_headers[slot].palette_size;
    uint idx = read_palette_index_at(slot, plane_count, coord);
    return chunk_headers[slot].palette[min(idx, max(palette_size, 1u) - 1u)];
}
