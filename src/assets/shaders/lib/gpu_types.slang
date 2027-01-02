import lib.constants;

struct ChunkGenerationJob {
    int3 chunk_world_origin;
    uint storage_slot_index;
    int  mirror_ring_slot;
    uint generation_flags;
    uint _padding[2];
};

struct ChunkHeader {
    uint palette_size;
    uint plane_count;
    uint special_voxel_count;
    uint flags;
    uint palette[PALETTE_SIZE_MAXIMUM];
    uint refcount[PALETTE_SIZE_MAXIMUM];
};

struct SparseVoxelHeader {
    uint grid_dimension;
    uint source_size_x;
    uint source_size_y;
    uint source_size_z;
    uint palette_count;
    uint occupied_count;
    uint reserved_0;
    uint reserved_1;
};

struct SparseTemplateDescriptor {
    uint bitmask_word_offset;
    uint palette_offset;
    uint color_offset; // em bytes no pool de índices (4 índices u8 por word)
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
    // ver TEXTURE_FACE_* em constants.slang
    uint   albedo_faces[6];
    uint   rotation;
    uint   emitter_def_index;
    float  base_opacity;
    float3 emission_color;
    float  base_roughness;
    float  base_metallic;
    float  volume_absorption;
    // bits 0..1 = tipo de tom (0 nenhum, 1 grama, 2 folhagem) | bits 8..13 = faces +X, -X, +Y, -Y, +Z, -Z
    uint   biome_tint;
    // 0 = sem máscara; n = camada n - 1 da textura
    uint   biome_tint_mask;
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
};

struct NoiseGraphHeader {
    uint  op_start;
    uint  op_count;
    uint  seed_salt;
    float default_value;
};

struct NoiseNodeOp {
    uint  kind;
    uint  sub_op;
    uint  dst_reg;
    uint  src_a;
    uint  src_b;
    uint  src_c;
    uint  jump_if_false;
    uint  seed_offset;
    uint  noise_type;
    uint  octaves;
    float param0;
    float param1;
    float param2;
    float param3;
    uint  extra0;
    uint  extra1;
};

struct ColumnTileSample {
    uint  packed_height_biome; // bits 0..15 = height | bits 16..30 = biome_index | bit 31 = coluna aceita cavernas
    float raw_height;
};

struct BiomeGlobals {
    float2   offset_mundial;
    uint     semente;
    uint     num_biomas;
    uint     num_camadas_total;
    float    forca_distorcao;
    float    limiar_transicao;
    float    frequencia_temperatura;
    float    frequencia_umidade;
    uint     num_graphs;
    uint     terrain_graph_id;
    uint     erosion_graph_id;
    uint     temperature_graph_id;
    uint     humidity_graph_id;
    float    sea_level;
    float    lapse_rate;
    float    height_scale;
    float    cliff_slope_threshold;
    uint64_t graph_headers_address;
    uint64_t graph_ops_address;
    uint64_t column_tiles_address;
    uint64_t hydrology_table_address;
    uint2    hydrology_table_meta;
};

struct BiomeDefinition {
    float2   centro_climatico;
    float    altura_base;
    uint     bloco_superficie;
    uint     bloco_subsuperficie;
    uint     bloco_profundo;
    uint     profundidade_subsuperficie;
    uint     layer_start;
    uint     layer_count;
    uint     flags; // bit 0 = permitePlantas | bit 1 = subterraneo
    uint     plant_block_id;
    uint     packed_structures; // bits [0..16) = first_structure_entry | bits [16..32) = structure_entry_count
    uint     generator_type_id;
    uint     custom_params_size;
    uint64_t custom_params_address;
    float    altura_ideal;
    float    peso_altura;
    uint     cave_depth_range[2];
};

struct WorldgenProbeGlobals {
    uint64_t request_address;
    uint64_t result_address;
    uint     count;
    uint     padding[3];
};

struct VegetationSiteRule {
    uint  flags;
    uint  identity_hash;
    uint  soil_first;
    uint  soil_count;
    int   altitude_min;
    int   altitude_max;
    float slope_min;
    float slope_max;
    float temperature_min;
    float temperature_max;
    float humidity_min;
    float humidity_max;
    float water_distance_min;
    float water_distance_max;
    float density;
    float group_radius;
    int   group_distance;
    float group_outside;
    uint  reserved[2];
};

struct VegetationGlobals {
    uint64_t request_address;
    uint64_t result_address;
    uint64_t rules_address;
    uint64_t biome_ranges_address;
    uint64_t biome_members_address;
    uint64_t soil_address;
    uint     tile_count;
    uint     flags;
    uint     padding[2];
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
    uint   stamp_job_count;
    uint64_t geometry_address;
};

struct VisibleChunk {
    int3 chunk_world_origin;
    uint storage_slot_index;
    uint neighbor_slots[6]; // ordem: +X,-X,+Y,-Y,+Z,-Z (mesma de FACE_NORMALS)
    uint transition_flags;  // bits 0..1 = modo dither (0 inativo, 1 saindo, 2 entrando); demais = 0
    uint transition_param;
};

struct CoarseChunkHeader {
    uint flags;
    uint occupied_count;
    uint revision;
    uint reserved;
};

struct VisibleCoarseChunk {
    int3 chunk_world_origin;
    uint storage_slot_index;
    uint neighbor_slots[6]; // ordem: +X,-X,+Y,-Y,+Z,-Z; ausente = NEIGHBOR_SLOT_INVALID
    uint transition_flags;  // bits 0..1 = estado de transição; demais = 0
    uint transition_param;
};

struct CoarseGenerationJob {
    int3 chunk_world_origin;
    uint storage_slot_index;
    uint revision;
    uint generation;
    uint source_full_slot;
    uint result_flags;
};

struct EditChunkJob {
    uint storage_slot_index;
    uint first_edit;
    uint edit_count;
    uint _padding;
};

struct StampChunkJob {
    uint batch_chunk_index;
    int  mirror_ring_slot;
    uint first_edit;
    uint edit_count;
};

struct CoarseStampJob {
    uint storage_slot_index;
    uint first_cell;
    uint cell_count;
    uint batch_job_index;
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
    uint   transition     : TEXCOORD1; // bits 0..1 = modo (0/1 sai/2 entra) | bits 8..15 = peso 0..255 | bits 16..18 = face + 1 | bit 19 = malha coarse | bits 20..23 = miolo da folhagem 0..15
};

struct HeavyTemplate {
    uint  meshlet_base;
    uint  meshlet_count;
    uint  lod_info; // lo16 = índice do LOD, hi16 = total de LODs
    float lod_error;
};

struct TemplateMeshlet {
    uint  vertex_offset;
    uint  vertex_count;
    uint  triangle_offset;
    uint  triangle_count;
    uint  uv_offset;
    uint  cull_mask; // bits 0..5 = faces; bit 6 = nunca cull
    float center_x;
    float center_y;
    float center_z;
    float radius;
    uint  cone_axis_s8;
    float cone_cutoff;
};

struct HeavyWorkItem {
    uint chunk_voxel; // visible_index (16 bits) | dense_index (15 bits) << 16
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
    // xyzw = width, height, frame_index, flags (bit 0 = GI; bits 1..2 = debug_view; bit 4 = histórico válido)
    float4   viewport_and_flags;
    // x: alpha (0.05); y: t_max secundário (64 u); z: histórico inválido (1 = reset); w: raio máximo de path tracing
    float4   gi_parameters;
    float4   previous_camera_position;
    uint     albedo_mip_level;
    uint     mob_shadow_disc_count;
    uint64_t surface_cache_globals_address;
    uint64_t light_state_address;
    uint64_t light_instances_address;
    uint64_t dynamic_entity_lights_address;
    uint64_t light_id_table_address;
    uint64_t light_grid_headers_address;
    uint64_t light_grid_indices_address;
    uint64_t di_reservoirs_a_address;
    uint64_t di_reservoirs_b_address;
    column_major float4x4 inv_view_projection_matrix;
    column_major float4x4 prev_inv_view_projection_matrix;
    uint64_t wf_ray_queue_address;
    uint64_t wf_hit_queue_address;
    uint64_t wf_shadow_queue_address;
    uint64_t wf_counters_address;
    uint64_t gi_reservoirs_a_address;
    uint64_t gi_reservoirs_b_address;
    uint64_t gi_reservoirs_temp_address;
    uint64_t mob_shadow_discs_address;
    uint64_t fluid_globals_address;
    uint64_t sky_exposure_address;
    uint64_t subvoxel_globals_address;
    uint64_t di_tile_activity_address;
};

struct SubvoxelGridHeader {
    uint coarse_mask[2];
    // bits 0..3 = min_x | bits 4..7 = min_y | bits 8..11 = min_z | bits 12..15 = max_x | bits 16..19 = max_y | bits 20..23 = max_z | bit 24 = has_opaque | bit 25 = has_translucent
    uint packed_bounds_and_flags;
    uint occupied_count;
};

struct SubvoxelSlotGpu {
    SubvoxelGridHeader header;
    uint occupancy[128];
    uint color_rgb565_packed[2048];
    uint alpha4[512];
};

struct SubvoxelRenderInstance {
    int3 world_voxel;
    uint block_id;
    uint shape_slot;
    uint packed_bounds_and_flags;
    uint rotation_and_meta;
    uint reserved;
};

struct SubvoxelHashEntry {
    int3 world_voxel;
    // 0xFFFF_FFFF = vazio | bits 0..23 = shape_slot | bits 24..25 = rotation_yaw
    uint slot_and_rot;
};

struct SubvoxelGlobals {
    uint64_t shape_slots_address;
    uint64_t instances_address;
    uint64_t opaque_outside_items_address;
    uint64_t opaque_inside_items_address;
    uint64_t translucent_items_address;
    uint64_t indirect_cmds_address;
    uint64_t hash_table_address;
    uint     instance_count;
    uint     max_instances;
    uint     hash_mask;
    float    render_distance_sq;
    uint     flags;
    uint     padding[5];
};

struct FluidDefinition {
    float3 absorption_rgb;
    float  viscosity;
    float4 scattering_tint_and_alpha;
    float  density;
    float  flow_drag;
    float  roughness;
    float  ior;
    float3 emission_rgb;
    uint   flags; // bit 0 = OCEAN_DEFAULT | bit 1 = EXTINGUISH_FIRE | bit 2 = DAMAGING | bit 3 = WAVE_ANIMATION
};

struct HydroTileSample {
    uint packed_heights;   // bits 0..16 = river_bed_y (i16) | bits 16..32 = water_surface_y (i16)
    uint packed_flow_meta; // bits 0..8 = flow_dir_x (i8) | bits 8..16 = flow_dir_z (i8) | bits 16..24 = water_kind_and_bank | bits 24..32 = fluid_id
};

struct HydrologyTableSlot {
    int  region_x;
    int  region_z;
    uint tile_index;
    uint reserved;
};

struct HydrologyTableHeader {
    uint64_t slots_address;
    uint64_t tiles_address;
    uint     window_side;
    uint     tile_capacity;
    uint     region_size;
    uint     tile_res;
};

struct MacroWaterChunkDesc {
    int3  chunk_world_origin;
    float water_surface_y;
    uint  fluid_id;
    uint  body_id;
    uint  mask_flags;
    uint  reserved;
    uint  neighbor_slots[6];
    uint  padding[2];
};

struct FluidMicroParticle {
    float3 position;
    float  ttl;
    float3 velocity;
    uint   packed_color_size;
};

struct FluidGlobals {
    uint64_t fluid_definitions_address;
    uint64_t fluid_occupancy_pool_address;
    uint64_t fluid_cell_pool_address;
    uint64_t fluid_chunk_slots_address;
    uint64_t fluid_work_queue_address;
    uint64_t macro_water_chunks_address;
    uint64_t micro_particles_address;
    uint64_t micro_particle_state_address;
    uint64_t coarse_fluid_occupancy_pool_address;
    uint64_t coarse_fluid_id_pool_address;
    uint64_t coarse_fluid_work_queue_address;
    uint64_t settled_surfaces_address;
    float4   camera_fluid_state;
    uint4    counts;
    uint4    reserved;
    uint64_t river_falls_address;
    uint     river_fall_block_count;
    float    river_fall_reach;
};

struct RiverFallBlock {
    int  world_x;
    int  world_z;
    uint film_mask;
    uint flow_directions;
    uint packed_levels[18];
};

struct MobShadowDisc {
    float3 center_world;
    float  radius;
};

struct WfRayItem {
    float origin_x;
    float origin_y;
    float origin_z;
    uint  oct_dir;
    uint  pixel_and_flags; // bits 0..14 = half_x | bits 14..28 = pixel_y | bits 28..32 = flags
    uint  throughput_rgb9e5;
};

struct WfHitItem {
    float hit_x;
    float hit_y;
    float hit_z;
    float t;
    uint  normal_block; // bits 0..10 = oct_x | bits 10..20 = oct_y | bits 20..32 = block_id
    uint  pixel_and_flags; // bits 0..14 = half_x | bits 14..28 = pixel_y | bit 28 = parity | bit 29 = template_color
};

struct WfShadowRayItem {
    float origin_x;
    float origin_y;
    float origin_z;
    uint  oct_dir;
    float t_max;
    uint  radiance_rgb9e5;
    uint  pixel_and_flags; // bits 0..14 = half_x | bits 14..28 = pixel_y | bit 28 = parity | bit 29 = emitter_ray
};

struct GiReservoir {
    float hit_x;
    float hit_y;
    float hit_z;
    uint  hit_normal_flags; // bits 0..10 = oct_x | bits 10..20 = oct_y | bit 30 = valid | bit 31 = sky_miss
    uint  radiance_rgb9e5;
    uint  weight_and_meta; // bits 0..16 = f16 weight_y | bits 16..24 = M | bits 24..32 = age
};

struct SurfaceCacheHashEntry {
    uint key_lo;
    uint key_hi;
    uint tile_index;
    uint last_used_frame;
};

struct SurfaceCacheTileHeader {
    int  voxel_x;
    int  voxel_y;
    int  voxel_z;
    uint meta; // bits 0..3 = face_id | bit 3 = lod_1x1 | bit 4 = non_cubic | bit 5 = offscreen | bits 6..14 = dirty_boost | bits 14..32 = block_id
    uint last_used_frame;
    uint pool_slot_and_priority; // bits 0..20 = pool_slot | bits 20..32 = priority
};

struct SurfaceCacheLuxel {
    uint radiance_rgb9e5;
    uint stats_meta; // bits 0..16 = luma_variance_u16 | bits 16..24 = sample_count_m | bits 24..32 = age_and_flags
};

struct SurfaceCacheDirtySphere {
    float4 center_and_radius;
    uint4  max_m_and_flags;
};

struct SurfaceCacheGlobals {
    uint64_t hash_table_address;
    uint64_t tile_headers_address;
    uint64_t luxel_pool_4x4_address;
    uint64_t filtered_4x4_address;
    uint64_t luxel_pool_1x1_address;
    uint64_t filtered_1x1_address;
    uint64_t freelist_4x4_address;
    uint64_t freelist_1x1_address;
    uint64_t active_tiles_address;
    uint64_t counters_address;
    uint64_t ray_target_address;
    uint64_t ray_radiance_address;
    uint4    params_0;
    float4   params_1;
    SurfaceCacheDirtySphere dirty_spheres[SURFACE_CACHE_MAX_DIRTY_SPHERES];
};

struct TargetHighlight {
    int3 target_voxel;
    uint target_valid;
};

struct WindFieldGlobals {
    int3     origin;
    uint     padding;
    float2   rotation;
    uint64_t cells_address;
};

struct WindSourceData {
    float3 position;
    float  range;
    float3 direction;
    float  radius;
    float4 strength_and_padding;
};

struct WindGlobals {
    float2 velocity;
    float  gustiness;
    float  field_blend;
    float2 gust_offset;
    float2 altitude_range;
    uint4  source_count_and_padding;
    WindFieldGlobals fields[2];
    WindSourceData   sources[WIND_MAX_SOURCES];
};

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
    float4 distance_fog;
    float4 celestial_sun_direction;
    float4 celestial_moon_direction;
    float4 sky_glow_color;
    float4 ambient_ground;
    float4 sky_tint;
    float4 fog_color_density;
    float4 fog_height_params;
    float4 water_tint;
    float4 cloud_layer;
    float4 cloud_motion;
    float4 wind_and_time;
    int4   biome_map_window;
    uint64_t biome_tint_address;
    uint64_t cloud_map_address;
    uint64_t particle_globals_address;
    uint64_t wind_globals_address;
};

struct UndergroundGlobals {
    uint64_t cave_config_address;
    uint64_t cave_layers_address;
    uint64_t underground_climate_address;
    uint64_t underground_biomes_address;
    uint64_t underground_surface_filters_address;
    uint64_t ore_rules_address;
    uint64_t ore_host_blocks_address;
    uint64_t ore_replace_pairs_address;
    uint64_t ore_biome_chances_address;
    uint64_t ore_proximity_rules_address;
    uint64_t ore_proximity_blocks_address;
    uint     cave_layer_count;
    uint     underground_biome_count;
    uint     ore_rule_count;
    uint     surface_biome_count;
    uint     cave_graph_id;
    uint     cave_graph_mode;
    float    cave_graph_threshold;
    // bit 0 = caves | bit 1 = underground biomes | bit 2 = ores
    uint     flags;
    uint     reserved_0;
    uint     reserved_1;
};

struct CaveConfigGpu {
    // bit 0 = enabled
    uint  flags;
    int   world_floor;
    int   maximum_depth;
    int   minimum_roof;
    int   sea_margin;
    int   water_guard_radius;
    uint  entrance_noise_type;
    uint  entrance_octaves;
    float entrance_frequency;
    float entrance_start;
    float entrance_full;
    uint  entrance_seed_offset;
};

struct CaveLayerGpu {
    uint  kind;
    // bit 0 = layer enabled
    uint  flags;
    uint  noise_type;
    uint  fractal_type;
    uint  octaves;
    uint  seed_offset;
    int   depth_min;
    int   depth_max;
    int   altitude_min;
    int   altitude_max;
    float frequency;
    float vertical_stretch;
    float threshold;
    float deep_widening;
    float lacunarity;
    float gain;
    float warp_amplitude;
    float warp_frequency;
    uint  reserved_0;
    uint  reserved_1;
};

struct UndergroundClimateGpu {
    float temperature_frequency;
    float humidity_frequency;
    float weirdness_frequency;
    float vertical_scale;
    uint  noise_type;
    uint  octaves;
    uint  temperature_graph_id;
    uint  humidity_graph_id;
    uint  weirdness_graph_id;
    uint  seed_offset;
    uint  flags;
    uint  reserved;
};

struct UndergroundBiomeGpu {
    uint  biome_index;
    // bit 0 = enabled | bit 1 = carving allowed
    uint  flags;
    int   depth_min;
    int   depth_max;
    int   altitude_min;
    int   altitude_max;
    float climate_target_x;
    float climate_target_y;
    float climate_target_z;
    float climate_weight;
    uint  deep_block;
    uint  floor_block;
    uint  subsurface_block;
    uint  wall_block;
    uint  ceiling_block;
    uint  floor_depth;
    float cave_width_scale;
    uint  surface_filter_first;
    uint  surface_filter_count;
    uint  reserved;
};

struct OreRuleGpu {
    uint  identity_hash;
    uint  default_block_id;
    // bit 0 = triangular distribution | bit 1 = uses climate bounds
    uint  flags;
    uint  vein_shape;
    uint  air_exposure_mode;
    int   altitude_min;
    int   altitude_max;
    int   depth_min;
    int   depth_max;
    int   distribution_peak;
    uint  vein_size_min;
    uint  vein_size_max;
    float veins_per_chunk;
    float chance;
    float air_exposure_discard_chance;
    float temperature_min;
    float temperature_max;
    float humidity_min;
    float humidity_max;
    uint  host_first;
    uint  host_count;
    uint  replace_first;
    uint  replace_count;
    uint  biome_chance_first;
    uint  biome_chance_count;
    uint  avoid_first;
    uint  avoid_count;
    uint  near_first;
    uint  near_count;
    int   priority;
    uint  reserved_0;
    uint  reserved_1;
};

struct OreReplacePair {
    uint host_block_id;
    uint ore_block_id;
};

struct OreBiomeChance {
    uint  biome_index;
    float multiplier;
};

struct OreProximityRule {
    uint block_first;
    uint block_count;
    uint radius;
    // bit 0 = matches hydrological water
    uint flags;
};
