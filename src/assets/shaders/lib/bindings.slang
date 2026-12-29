import lib.constants;
import lib.gpu_types;

[[vk::push_constant]] PushConstants push_constants;

[[vk::binding(0, 0)]]  RWStructuredBuffer<uint>                     temporary_dense_chunks;
[[vk::binding(1, 0)]]  StructuredBuffer<ChunkGenerationJob>         generation_jobs;
[[vk::binding(2, 0)]]  RWStructuredBuffer<uint>                     occupancy_pool;
[[vk::binding(3, 0)]]  RWStructuredBuffer<uint>                     material_plane_pool;
[[vk::binding(4, 0)]]  RWStructuredBuffer<ChunkHeader>              chunk_headers;
[[vk::binding(5, 0)]]  RWStructuredBuffer<SpecialVoxelRecord>       special_voxel_records;
[[vk::binding(6, 0)]]  StructuredBuffer<VisibleChunk>               visible_chunks;
[[vk::binding(7, 0)]]  StructuredBuffer<BlockDefinition>            global_block_registry;
[[vk::binding(8, 0)]]  Sampler2DArray                               block_albedo_textures;
[[vk::binding(9, 0)]]  Sampler2DArray                               block_pbr_textures;
[[vk::binding(10, 0)]] StructuredBuffer<MeshTemplate>               mesh_templates;
[[vk::binding(11, 0)]] StructuredBuffer<float4>                     template_vertices;
[[vk::binding(12, 0)]] StructuredBuffer<uint>                       template_triangles;
[[vk::binding(13, 0)]] StructuredBuffer<EditChunkJob>               edit_jobs;
[[vk::binding(14, 0)]] StructuredBuffer<uint>                       voxel_edits;
[[vk::binding(15, 0)]] RWStructuredBuffer<uint>                     edit_results;
[[vk::binding(16, 0)]] RWStructuredBuffer<uint16_t>                 mirror_export_ring;
[[vk::binding(17, 0)]] RWStructuredBuffer<uint>                     work_queue;
[[vk::binding(18, 0)]] RWStructuredBuffer<uint>                     chunk_result_flags;
[[vk::binding(19, 0)]] StructuredBuffer<float2>                     template_uvs;
[[vk::binding(20, 0)]] RWStructuredBuffer<uint16_t>                 mirror_heightmap_ring;
[[vk::binding(21, 0)]] ConstantBuffer<TargetHighlight>              target_highlight;
[[vk::binding(22, 0)]] StructuredBuffer<BiomeDefinition>            biome_definitions;
[[vk::binding(23, 0)]] StructuredBuffer<BiomeNoiseLayer>            biome_noise_layers;
[[vk::binding(24, 0)]] StructuredBuffer<BiomeGlobals>               biome_globals;
[[vk::binding(25, 0)]] ConstantBuffer<LightGlobals>                 light_globals;
// bits 0..15 = storage_slot_index | bits 16..31 = light_slot_index (0xFFFF = inválido)
[[vk::binding(26, 0)]] StructuredBuffer<uint>                       chunk_grid;
// Volume RGB de block light: uint16 por voxel, 4 bits por canal.
[[vk::binding(27, 0)]] RWStructuredBuffer<uint16_t>                 light_pool;
[[vk::binding(28, 0)]] StructuredBuffer<LightJob>                   light_jobs;
[[vk::binding(29, 0)]] StructuredBuffer<HeavyTemplate>              heavy_templates;
[[vk::binding(30, 0)]] StructuredBuffer<TemplateMeshlet>            template_meshlets;
[[vk::binding(31, 0)]] RWStructuredBuffer<uint>                     heavy_queue_state;
[[vk::binding(32, 0)]] RWStructuredBuffer<HeavyWorkItem>            heavy_queue_items;
[[vk::binding(33, 0)]] StructuredBuffer<uint>                       template_colors;
[[vk::binding(34, 0)]] RWStructuredBuffer<CoarseGenerationJob>      coarse_generation_jobs;
[[vk::binding(35, 0)]] RWStructuredBuffer<uint>                     coarse_occupancy_pool;
[[vk::binding(36, 0)]] RWStructuredBuffer<uint16_t>                 coarse_material_pool;
[[vk::binding(37, 0)]] RWStructuredBuffer<CoarseChunkHeader>          coarse_chunk_headers;
[[vk::binding(38, 0)]] StructuredBuffer<VisibleCoarseChunk>         coarse_visible_chunks;
[[vk::binding(39, 0)]] RWStructuredBuffer<uint>                     coarse_work_queue;
[[vk::binding(40, 0)]] StructuredBuffer<LightEmitterDefinition>     light_emitter_definitions;
[[vk::binding(41, 0)]] RWStructuredBuffer<uint>                     chunk_emitter_masks;
// sparse_color_indices: 4 índices u8 por word (byte baixo = menor índice linear).
[[vk::binding(42, 0)]] StructuredBuffer<SparseTemplateDescriptor>   sparse_template_descriptors;
[[vk::binding(43, 0)]] StructuredBuffer<uint>                       sparse_bitmasks;
[[vk::binding(44, 0)]] StructuredBuffer<uint>                       sparse_palettes;
[[vk::binding(45, 0)]] StructuredBuffer<uint>                       sparse_color_indices;
[[vk::binding(46, 0)]] StructuredBuffer<StampChunkJob>              stamp_jobs;
[[vk::binding(47, 0)]] StructuredBuffer<uint>                       stamp_edits;
[[vk::binding(48, 0)]] StructuredBuffer<CoarseStampJob>             coarse_stamp_jobs;
[[vk::binding(49, 0)]] StructuredBuffer<uint>                       coarse_stamp_cells;
[[vk::binding(50, 0)]] StructuredBuffer<WorldgenProbeGlobals>       worldgen_probe_globals;
[[vk::binding(51, 0)]] StructuredBuffer<VegetationGlobals>          vegetation_globals;
[[vk::binding(52, 0)]] StructuredBuffer<UndergroundGlobals>         underground_globals;

[[vk::binding(0, 1)]]  Texture2D<float>           depth_image;
[[vk::binding(1, 1)]]  Texture2D<uint>            guide_normal_block_image;
[[vk::binding(2, 1)]]  Texture2D<float4>          albedo_roughness_image;
[[vk::binding(3, 1)]]  RWTexture2D<float4>        radiance_image;
[[vk::binding(4, 1)]]  RWTexture2D<float4>        history_a_image;
[[vk::binding(5, 1)]]  RWTexture2D<float4>        history_b_image;
[[vk::binding(6, 1)]]  RWTexture2D<float4>        filtered_output_image;
[[vk::binding(7, 1)]]  RWTexture2D<float4>        direct_radiance_image;
[[vk::binding(8, 1)]]  RWTexture2D<float4>        direct_filtered_image;
[[vk::binding(9, 1)]]  Sampler2D                  hiz_pyramid_sampled;
[[vk::binding(10, 1)]] ConstantBuffer<RtGlobals>  rt_globals;
[[vk::binding(11, 1)]] ConstantBuffer<HiZGlobals> hiz_globals;
[[vk::binding(12, 1)]] Texture2D<float>           prev_depth_image;
[[vk::binding(13, 1)]] Texture2D<uint>            prev_guide_normal_block_image;
[[vk::binding(14, 1)]] Texture2D<float4>          oit_accum_image;
[[vk::binding(15, 1)]] Texture2D<float>           oit_reveal_image;
[[vk::binding(16, 1)]] Texture2D<float4>          cloud_image;
[[vk::binding(17, 1)]] RWTexture2D<float4>        cloud_output_image;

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

uint*          entity_di_tile_activity_ptr()   { return (uint*)rt_globals.di_tile_activity_address; }

WfRayItem*       wf_ray_queue_ptr()            { return (WfRayItem*)rt_globals.wf_ray_queue_address; }
WfHitItem*       wf_hit_queue_ptr()            { return (WfHitItem*)rt_globals.wf_hit_queue_address; }
WfShadowRayItem* wf_shadow_queue_ptr()         { return (WfShadowRayItem*)rt_globals.wf_shadow_queue_address; }
uint*            wf_counters_ptr()             { return (uint*)rt_globals.wf_counters_address; }
GiReservoir*     gi_reservoirs_a_ptr()         { return (GiReservoir*)rt_globals.gi_reservoirs_a_address; }
GiReservoir*     gi_reservoirs_b_ptr()         { return (GiReservoir*)rt_globals.gi_reservoirs_b_address; }
GiReservoir*     gi_reservoirs_temp_ptr()      { return (GiReservoir*)rt_globals.gi_reservoirs_temp_address; }
SurfaceCacheGlobals* surface_cache_globals_ptr() { return (SurfaceCacheGlobals*)rt_globals.surface_cache_globals_address; }
FluidGlobals* fluid_globals_ptr() { return (FluidGlobals*)rt_globals.fluid_globals_address; }
SubvoxelGlobals* subvoxel_globals_ptr() { return (SubvoxelGlobals*)rt_globals.subvoxel_globals_address; }
