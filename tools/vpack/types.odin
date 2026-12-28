package vpack

MAX_BLOCK_ID :: 65535
MAX_ASSET_TEXTURE_DIM :: 256

MAX_TEMPLATE_VERTICES :: 32
MAX_TEMPLATE_TRIANGLES :: 24
TEMPLATE_FLAG_HAS_FLUSH_FACES :: u32(1)
TEMPLATE_FLAG_HEAVY :: u32(2)
TEMPLATE_FLAG_FULL_CUBE :: u32(4)
TEMPLATE_FLAG_VMESH :: u32(8)
TEMPLATE_FLAG_SPARSE_PRESENT :: u32(16)
CULL_FACE_NEVER :: u32(7)
CULL_MASK_NEVER_BIT :: u32(0x40)
NO_TEMPLATE_UV_OFFSET :: u32(0xFFFFFFFF)

HEAVY_MESHLET_MAX_VERTICES :: u32(64)
HEAVY_MESHLET_MAX_TRIANGLES :: u32(126)

VMESH_MAGIC :: "VMSH"
VMESH_VERSION :: u32(3)

SPARSE_GRID_SIZE :: u32(32)
SPARSE_BITMASK_WORDS :: 1024
SPARSE_PALETTE_MAX :: 256
SPARSE_CELL_COUNT :: 32768

BLOCK_DEFINITION_FLAG_TRANSPARENT :: u32(1)
BLOCK_DEFINITION_FLAG_NON_SOLID :: u32(2)
BLOCK_DEFINITION_FLAG_CAST_SHADOWS :: u32(4)
BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER :: u32(8)
	BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL :: u32(16)
	BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES :: u32(32)
BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK :: u32(64)
BLOCK_DEFINITION_FLAG_TRANSLUCENT :: u32(128)
// bit 8 = HAS_ECS_ENTITY
BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY :: u32(256)
BLOCK_DEFINITION_FLAG_SUBVOXEL :: u32(512)

// bits 0..2 = yaw (0=0, 1=90, 2=180, 3=270) | bits 2..4 = axis (0=Y, 1=X, 2=Z) | bit 4 = flip_y
BLOCK_ROTATION_YAW_MASK :: u32(3)
BLOCK_ROTATION_AXIS_SHIFT :: u32(2)
BLOCK_ROTATION_AXIS_MASK :: u32(3)
BLOCK_ROTATION_AXIS_Y :: u32(0)
BLOCK_ROTATION_AXIS_X :: u32(1)
BLOCK_ROTATION_AXIS_Z :: u32(2)
BLOCK_ROTATION_FLIP_Y_BIT :: u32(1 << 4)

BLOCK_ORIENTATION_NONE :: u32(0)
BLOCK_ORIENTATION_HORIZONTAL :: u32(1)
BLOCK_ORIENTATION_AXIS :: u32(2)
BLOCK_ORIENTATION_STAIRS :: u32(3)

BLOCK_ID_WARN_THRESHOLD :: u32(3000)
MAX_RENDERABLE_BLOCK_ID :: u32(4094)

ENTITY_PREFAB_TARGET_BLOCK :: u8(0)
ENTITY_PREFAB_TARGET_MOB :: u8(1)
ENTITY_PREFAB_TARGET_STRUCTURE :: u8(2)

// bit 0 = FUEL_CONSUMER | bit 1 = MODULATE_LIGHT
BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER :: u32(1)
BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT :: u32(2)
BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME :: u32(0xFFFFFFFF)

PHYSICS_FLAG_BLOCKING :: u32(1)
PHYSICS_FLAG_HITTABLE :: u32(2)
PHYSICS_FLAG_CLIMBABLE :: u32(4)
PHYSICS_FLAG_LIQUID :: u32(8)
PHYSICS_FLAG_SUBVOXEL_EXACT :: u32(16)
PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB :: u32(32)
PHYSICS_DEFAULT_FRICTION :: f32(0.6)
PHYSICS_DEFAULT_RESTITUTION :: f32(0.0)

LIGHT_TYPE_POINT :: u32(0)
LIGHT_TYPE_SPOT :: u32(1)
LIGHT_TYPE_DIRECTIONAL :: u32(2)
LIGHT_TYPE_AURA :: u32(3)
// bits 0..3 = light_type | bits 4..15 = flags
LIGHT_FLAG_CAST_SHADOWS :: u32(1) << 4
LIGHT_FLAG_LOCAL_ROTATION :: u32(1) << 5
LIGHT_FLAG_FLICKER :: u32(1) << 6
LIGHT_FLAG_AURA_BOX :: u32(1) << 7

BIOME_TINT_KIND_GRASS :: u32(1)
BIOME_TINT_KIND_FOLIAGE :: u32(2)
BIOME_TINT_FACE_SHIFT :: u32(8)
BLOCK_WIND_STYLE_BLADE :: u32(1)
BLOCK_WIND_STYLE_LEAVES :: u32(2)
BLOCK_WIND_STYLE_HANGING :: u32(3)
BLOCK_WIND_STYLE_SHIFT :: u32(2)
BLOCK_WIND_STRENGTH_SHIFT :: u32(4)
BLOCK_WIND_STRENGTH_MAXIMUM :: u32(15)

BIOME_DEFAULT_SEED :: u32(1337)
BIOME_DEFAULT_DISTORTION :: f32(24)
BIOME_DEFAULT_TRANSITION_THRESHOLD :: f32(0.15)
BIOME_DEFAULT_TEMPERATURE_FREQUENCY :: f32(0.001)
BIOME_DEFAULT_HUMIDITY_FREQUENCY :: f32(0.002)
BIOME_DEFAULT_SUBSURFACE_DEPTH :: u32(8)

BIOME_NOISE_TYPE_SIMPLEX :: u32(0)
BIOME_NOISE_TYPE_PERLIN :: u32(1)
BIOME_NOISE_TYPE_CELLULAR :: u32(2)

BIOME_NOISE_OP_ADD :: u32(0)
BIOME_NOISE_OP_SUBTRACT :: u32(1)

BIOME_FLAG_PERMITE_PLANTAS :: u32(1)
BIOME_FLAG_UNDERGROUND :: u32(2)

BIOME_DEFAULT_SEA_LEVEL :: f32(28.0)
BIOME_DEFAULT_LAPSE_RATE :: f32(0.45)
BIOME_DEFAULT_HEIGHT_SCALE :: f32(48.0)
BIOME_DEFAULT_CLIFF_SLOPE_THRESHOLD :: f32(1.5)
NOISE_GRAPH_INVALID_ID :: u32(0xFFFFFFFF)

BIOME_MIN_HEIGHT :: f32(1)
BIOME_MAX_HEIGHT :: f32(32767)

VMOD_MAGIC :: [4]u8{'V', 'M', 'O', 'D'}
VMOD_VERSION :: u32(1)

VPCK_MAGIC :: [4]u8{'V', 'P', 'C', 'K'}
VPCK_VERSION :: u32(17)

MAX_FLUID_ID :: 255
// bit 0 = OCEAN_DEFAULT | bit 1 = EXTINGUISH_FIRE | bit 2 = DAMAGING | bit 3 = WAVE_ANIMATION
FLUID_FLAG_OCEAN_DEFAULT :: u32(1 << 0)
FLUID_FLAG_EXTINGUISH_FIRE :: u32(1 << 1)
FLUID_FLAG_DAMAGING :: u32(1 << 2)
FLUID_FLAG_WAVE_ANIMATION :: u32(1 << 3)

FluidDefinition :: struct #packed {
	absorption_rgb:            [3]f32,
	viscosity:                 f32,
	scattering_tint_and_alpha: [4]f32,
	density:                   f32,
	flow_drag:                 f32,
	roughness:                 f32,
	ior:                       f32,
	emission_rgb:              [3]f32,
	flags:                     u32,
}

#assert(size_of(FluidDefinition) == 64)

WASM_MAGIC :: [4]u8{0x00, 0x61, 0x73, 0x6D}

VpackWasmModule :: struct {
	handler_name: string,
	wasm_bytes:   []u8,
}

VpackEcsWasmModule :: struct {
	mod_id:      string,
	module_name: string,
	wasm_bytes:  []u8,
}

VpackEntityPrefab :: struct {
	target_kind:    u8,
	target_id:      u32,
	component_name: string,
	raw_bytes:      []u8,
}

VpackWorldgenModule :: struct {
	module_name:  string,
	slang_source: string,
}

VpackWorldgenGraph :: struct {
	graph_name:  string,
	json_source: string,
}

VpackWorldgenConfig :: struct {
	pipeline_name:           string,
	default_biome_generator: string,
}

TEXTURE_MIP_LEVELS_CAP :: 9

STRUCTURE_CELL_SIZE :: 16
MAX_STRUCTURE_EXTENT_XZ :: 32
MAX_STRUCTURE_EXTENT_Y :: 64
MAX_WFC_EXTENT_XZ :: 128
MAX_WFC_EXTENT_Y :: 64
STRUCTURE_KEY_CAPACITY :: 56

STRUCTURE_KIND_STATIC :: u32(0)
STRUCTURE_KIND_PROCEDURAL :: u32(1)
STRUCTURE_KIND_WFC :: u32(2)

STRUCTURE_EVENT_NONE :: u32(0)
STRUCTURE_EVENT_ON_SPAWN :: u32(1) << 0
STRUCTURE_EVENT_ON_BROKEN :: u32(1) << 1
STRUCTURE_EVENT_ON_REPLACED :: u32(1) << 2
STRUCTURE_EVENT_ON_TICK :: u32(1) << 3

// bit 0 = RANDOM_YAW | bit 1 = CARVE_AIR | bit 2 = WEATHERING
STRUCTURE_FLAG_RANDOM_YAW :: u32(1) << 0
STRUCTURE_FLAG_CARVE_AIR :: u32(1) << 1
STRUCTURE_FLAG_WEATHERING :: u32(1) << 2

BlockDefinition :: struct {
	mesh_template_index: u32,
	pbr_texture_index:   u32,
	flags:               u32,
	albedo_faces:        [6]u32,
	rotation:            u32,
	emitter_def_index:   u32,
	base_opacity:        f32,
	emission_color:      [3]f32,
	base_roughness:      f32,
	base_metallic:       f32,
	volume_absorption:   f32,
	// bits 0..2 = tipo (0 nenhum, 1 grama, 2 folhagem) | bits 8..14 = faces +X,-X,+Y,-Y,+Z,-Z
	biome_tint:          u32,
	// 0 = sem mascara | n = camada de textura n - 1
	biome_tint_mask:     u32,
}

BlockRotationEntry :: struct {
	base_block_id:    u32,
	orientation_kind: u32,
	yaw_variants:     [4]u32,
	axis_variants:    [3]u32,
	flipped_block_id: u32,
}

PhysicsDefinition :: struct {
	flags:       u32,
	friction:    f32,
	restitution: f32,
}

BlockBehaviorDefinition :: struct #packed {
	// bit 0 = FUEL_CONSUMER | bit 1 = MODULATE_LIGHT
	flags:                   u32,
	fuel_capacity:           f32,
	fuel_burn_rate_per_tick: f32,
	depleted_block_id:       u32,
	tick_period:             u32,
	min_light_scale:         f32,
	low_fuel_threshold:      f32,
	reserved:                u32,
}

#assert(size_of(BlockBehaviorDefinition) == 32)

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

BiomeGlobals :: struct {
	offset_mundial:         [2]f32,
	semente:                u32,
	num_biomas:             u32,
	num_camadas_total:      u32,
	forca_distorcao:        f32,
	limiar_transicao:       f32,
	frequencia_temperatura: f32,
	frequencia_umidade:     f32,
	num_graphs:             u32,
	terrain_graph_id:       u32,
	erosion_graph_id:       u32,
	temperature_graph_id:   u32,
	humidity_graph_id:      u32,
	sea_level:              f32,
	lapse_rate:             f32,
	height_scale:           f32,
	cliff_slope_threshold:  f32,
	graph_headers_address:  u64,
	graph_ops_address:      u64,
	column_tiles_address:    u64,
	hydrology_table_address: u64,
	hydrology_table_meta:    [2]u32,
}

BiomeDefinition :: struct {
	centro_climatico:           [2]f32,
	altura_base:                f32,
	bloco_superficie:           u32,
	bloco_subsuperficie:        u32,
	bloco_profundo:             u32,
	profundidade_subsuperficie: u32,
	layer_start:                u32,
	layer_count:                u32,
	flags:                      u32, // bit 0 = permitePlantas | bit 1 = subterraneo
	plant_block_id:             u32,
	packed_structures:          u32, // bits [0..16) = first_structure_entry | bits [16..32) = structure_entry_count
	generator_type_id:          u32,
	custom_params_size:         u32,
	custom_params_address:      u64,
	altura_ideal:               f32,
	peso_altura:                f32,
	cave_depth_range:           [2]u32,
}

BiomeNoiseLayer :: struct {
	amplitude:  f32,
	frequencia: f32,
	oitavas:    u32,
	tipo:       u32,
	operacao:   u32,
	padding:    [3]u32,
}

Texture_Mip_Level_Info :: struct {
	width:  u32,
	height: u32,
	offset: u64,
	size:   u64,
}

Texture_Mip_Chain :: struct {
	pixels:        []u8,
	levels:        [TEXTURE_MIP_LEVELS_CAP]Texture_Mip_Level_Info,
	level_count:   u32,
	width:         u32,
	height:        u32,
	layers:        u32,
	total_bytes:   u64,
	mip0_bytes:    u64,
	generation_ms: f64,
}

StructureDefinition :: struct {
	kind:             u32,
	flags:            u32,
	event_mask:       u32,
	tick_interval_ms: u32,
	size:             [3]u32,
	anchor_offset:    [3]i32,
	voxel_offset:     u32,
	palette_offset:   u32,
	palette_count:    u32,
	param_offset:     u32,
	param_count:      u32,
	reserved:         u32,
}

BiomeStructureEntry :: struct {
	structure_index:        u32,
	spawn_chance_per_mille: u32,
	min_terrain_y:          i32,
	max_terrain_y:          i32,
}

StampChunkJob :: struct {
	batch_chunk_index: u32,
	mirror_ring_slot:  i32,
	first_edit:        u32,
	edit_count:        u32,
}

CoarseStampJob :: struct {
	storage_slot_index: u32,
	first_cell:         u32,
	cell_count:         u32,
	padding:            u32,
}

StructurePaletteEntry :: struct {
	key:        [STRUCTURE_KEY_CAPACITY]u8,
	key_length: u32,
	block_id:   u32,
}

StructureParam :: struct {
	key:        [STRUCTURE_KEY_CAPACITY]u8,
	key_length: u32,
	value:      f32,
}

#assert(size_of(BlockDefinition) == 80)
#assert(size_of(BlockRotationEntry) == 40)
#assert(offset_of(BlockDefinition, albedo_faces) == 12)
#assert(offset_of(BlockDefinition, emitter_def_index) == 40)
#assert(offset_of(BlockDefinition, emission_color) == 48)
#assert(size_of(PhysicsDefinition) == 12)
#assert(size_of(LightEmitterDefinition) == 80)
#assert(size_of(MeshTemplate) == 32)
#assert(size_of(VmeshHeader) == 32)
#assert(size_of(SparseVoxelHeader) == 32)
#assert(size_of(SparseTemplateDescriptor) == 32)
#assert(size_of(HeavyTemplate) == 16)
#assert(size_of(TemplateMeshlet) == 48)
#assert(size_of(BiomeGlobals) == 112)
#assert(size_of(BiomeDefinition) == 80)
#assert(offset_of(BiomeDefinition, plant_block_id) == 40)
#assert(offset_of(BiomeDefinition, packed_structures) == 44)
#assert(offset_of(BiomeDefinition, generator_type_id) == 48)
#assert(offset_of(BiomeDefinition, custom_params_size) == 52)
#assert(offset_of(BiomeDefinition, custom_params_address) == 56)
#assert(size_of(BiomeNoiseLayer) == 32)
#assert(size_of(Texture_Mip_Level_Info) == 24)
#assert(size_of(StructureDefinition) == 64)
#assert(size_of(BiomeStructureEntry) == 16)
#assert(size_of(StampChunkJob) == 16)
#assert(size_of(CoarseStampJob) == 16)
#assert(size_of(StructurePaletteEntry) == 64)
#assert(size_of(StructureParam) == 64)
