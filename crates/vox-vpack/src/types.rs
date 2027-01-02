use bytemuck::{Pod, Zeroable};

use crate::texture_animation::texture_face_layer;

pub const MAX_BLOCK_ID: usize = 65535;
pub const MAX_ASSET_TEXTURE_DIM: u32 = 256;

pub const MAX_TEMPLATE_VERTICES: u32 = 32;
pub const MAX_TEMPLATE_TRIANGLES: u32 = 24;
pub const TEMPLATE_FLAG_HAS_FLUSH_FACES: u32 = 1;
pub const TEMPLATE_FLAG_HEAVY: u32 = 2;
pub const TEMPLATE_FLAG_FULL_CUBE: u32 = 4;
pub const TEMPLATE_FLAG_VMESH: u32 = 8;
pub const TEMPLATE_FLAG_SPARSE_PRESENT: u32 = 16;
pub const CULL_FACE_NEVER: u32 = 7;
pub const CULL_MASK_NEVER_BIT: u32 = 0x40;
pub const NO_TEMPLATE_UV_OFFSET: u32 = 0xFFFF_FFFF;

pub const HEAVY_MESHLET_MAX_VERTICES: u32 = 64;
pub const HEAVY_MESHLET_MAX_TRIANGLES: u32 = 126;

pub const VMESH_MAGIC: [u8; 4] = *b"VMSH";
pub const VMESH_VERSION: u32 = 3;

pub const SPARSE_GRID_SIZE: u32 = 32;
pub const SPARSE_BITMASK_WORDS: usize = 1024;
pub const SPARSE_PALETTE_MAX: usize = 256;
pub const SPARSE_CELL_COUNT: usize = 32768;

pub const BLOCK_DEFINITION_FLAG_TRANSPARENT: u32 = 1;
pub const BLOCK_DEFINITION_FLAG_NON_SOLID: u32 = 2;
pub const BLOCK_DEFINITION_FLAG_CAST_SHADOWS: u32 = 4;
pub const BLOCK_DEFINITION_FLAG_DYNAMIC_LIGHT_EMITTER: u32 = 1 << 3;
pub const BLOCK_DEFINITION_FLAG_NO_NEIGHBOR_CULL: u32 = 1 << 4;
pub const BLOCK_DEFINITION_FLAG_RENDER_INNER_FACES: u32 = 1 << 5;
pub const BLOCK_DEFINITION_FLAG_CULL_SAME_BLOCK: u32 = 1 << 6;
// bit 0 = TRANSPARENT | bit 1 = NON_SOLID | bit 2 = CAST_SHADOWS | bit 3 = DYNAMIC_LIGHT_EMITTER | bit 4 = NO_NEIGHBOR_CULL | bit 5 = RENDER_INNER_FACES | bit 6 = CULL_SAME_BLOCK | bit 7 = TRANSLUCENT | bit 8 = HAS_ECS_ENTITY | bit 9 = SUBVOXEL
pub const BLOCK_DEFINITION_FLAG_TRANSLUCENT: u32 = 1 << 7;
pub const BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY: u32 = 1 << 8;
pub const BLOCK_DEFINITION_FLAG_SUBVOXEL: u32 = 1 << 9;
// bit 10 = FOLIAGE_TUFTS | bit 11 = FOLIAGE_SCATTER | bit 12 = FOLIAGE_SOFT_LIGHT
pub const BLOCK_DEFINITION_FLAG_FOLIAGE_TUFTS: u32 = 1 << 10;
pub const BLOCK_DEFINITION_FLAG_FOLIAGE_SCATTER: u32 = 1 << 11;
pub const BLOCK_DEFINITION_FLAG_FOLIAGE_SOFT_LIGHT: u32 = 1 << 12;

pub const ENTITY_PREFAB_TARGET_BLOCK: u8 = 0;
pub const ENTITY_PREFAB_TARGET_MOB: u8 = 1;
pub const ENTITY_PREFAB_TARGET_STRUCTURE: u8 = 2;

// bit 0 = FUEL_CONSUMER | bit 1 = MODULATE_LIGHT
pub const BLOCK_BEHAVIOR_FLAG_FUEL_CONSUMER: u32 = 1 << 0;
pub const BLOCK_BEHAVIOR_FLAG_MODULATE_LIGHT: u32 = 1 << 1;
pub const BLOCK_BEHAVIOR_DEPLETED_KEEP_SAME: u32 = u32::MAX;

// bit 0 = BLOCKING | bit 1 = HITTABLE | bit 2 = CLIMBABLE | bit 3 = LIQUID | bit 4 = SUBVOXEL_EXACT | bit 5 = SUBVOXEL_TIGHT_AABB
pub const PHYSICS_FLAG_BLOCKING: u32 = 1;
pub const PHYSICS_FLAG_HITTABLE: u32 = 2;
pub const PHYSICS_FLAG_CLIMBABLE: u32 = 4;
pub const PHYSICS_FLAG_LIQUID: u32 = 8;
pub const PHYSICS_FLAG_SUBVOXEL_EXACT: u32 = 1 << 4;
pub const PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB: u32 = 1 << 5;
pub const PHYSICS_DEFAULT_FRICTION: f32 = 0.6;
pub const PHYSICS_DEFAULT_RESTITUTION: f32 = 0.0;

pub const LIGHT_TYPE_POINT: u32 = 0;
pub const LIGHT_TYPE_SPOT: u32 = 1;
pub const LIGHT_TYPE_DIRECTIONAL: u32 = 2;
pub const LIGHT_TYPE_AURA: u32 = 3;
// bits 0..3 = light_type | bits 4..15 = flags
pub const LIGHT_FLAG_CAST_SHADOWS: u32 = 1 << 4;
pub const LIGHT_FLAG_LOCAL_ROTATION: u32 = 1 << 5;
pub const LIGHT_FLAG_FLICKER: u32 = 1 << 6;
pub const LIGHT_FLAG_AURA_BOX: u32 = 1 << 7;

pub const BIOME_DEFAULT_SEED: u32 = 1337;
pub const BIOME_DEFAULT_DISTORTION: f32 = 24.0;
pub const BIOME_DEFAULT_TRANSITION_THRESHOLD: f32 = 0.15;
pub const BIOME_DEFAULT_TEMPERATURE_FREQUENCY: f32 = 0.001;
pub const BIOME_DEFAULT_HUMIDITY_FREQUENCY: f32 = 0.002;
pub const BIOME_DEFAULT_SUBSURFACE_DEPTH: u32 = 8;

pub const BIOME_NOISE_TYPE_SIMPLEX: u32 = 0;
pub const BIOME_NOISE_TYPE_PERLIN: u32 = 1;
pub const BIOME_NOISE_TYPE_CELLULAR: u32 = 2;

pub const BIOME_NOISE_OP_ADD: u32 = 0;
pub const BIOME_NOISE_OP_SUBTRACT: u32 = 1;

pub const BIOME_FLAG_PERMITE_PLANTAS: u32 = 1;
pub const BIOME_FLAG_UNDERGROUND: u32 = 2;

pub const BIOME_DEFAULT_SEA_LEVEL: f32 = 28.0;
pub const BIOME_DEFAULT_LAPSE_RATE: f32 = 0.45;
pub const BIOME_DEFAULT_HEIGHT_SCALE: f32 = 48.0;
pub const BIOME_DEFAULT_CLIFF_SLOPE_THRESHOLD: f32 = 1.5;

pub const NOISE_GRAPH_INVALID_ID: u32 = u32::MAX;
pub const NOISE_GRAPH_MAX_REGISTERS: usize = 16;

pub const BIOME_MIN_HEIGHT: f32 = 1.0;
pub const BIOME_MAX_HEIGHT: f32 = 32767.0;

pub const VMOD_MAGIC: [u8; 4] = *b"VMOD";
pub const VMOD_VERSION: u32 = 1;

pub const VPCK_MAGIC: [u8; 4] = *b"VPCK";
pub const VPCK_VERSION_V2: u32 = 2;
pub const VPCK_VERSION_V3: u32 = 3;
pub const VPCK_VERSION_V4: u32 = 4;
pub const VPCK_VERSION_V5: u32 = 5;
pub const VPCK_VERSION_V6: u32 = 6;
pub const VPCK_VERSION_V7: u32 = 7;
pub const VPCK_VERSION_V8: u32 = 8;
pub const VPCK_VERSION_V9: u32 = 9;
pub const VPCK_VERSION_V10: u32 = 10;
pub const VPCK_VERSION_V11: u32 = 11;
pub const VPCK_VERSION_V12: u32 = 12;
pub const VPCK_VERSION_V13: u32 = 13;
pub const VPCK_VERSION_V14: u32 = 14;
pub const VPCK_VERSION_V15: u32 = 15;
pub const VPCK_VERSION_V16: u32 = 16;
pub const VPCK_VERSION_V17: u32 = 17;
pub const VPCK_VERSION_V18: u32 = 18;
pub const VPCK_VERSION: u32 = 19;

pub const TEXTURE_MIP_LEVELS_CAP: usize = 9;
pub const VPACK_SECTION_COUNT_V2: usize = 27;
pub const VPACK_SECTION_COUNT_V3: usize = 28;
pub const VPACK_SECTION_COUNT_V4: usize = 32;
pub const VPACK_SECTION_COUNT_V5: usize = 33;
pub const VPACK_SECTION_COUNT_V6: usize = 34;
pub const VPACK_SECTION_COUNT_V7: usize = 35;
pub const VPACK_SECTION_COUNT_V8: usize = 39;
pub const VPACK_SECTION_COUNT_V9: usize = 40;
pub const VPACK_SECTION_COUNT_V10: usize = 44;
pub const VPACK_SECTION_COUNT_V11: usize = 46;
pub const VPACK_SECTION_COUNT_V12: usize = 47;
pub const VPACK_SECTION_COUNT_V13: usize = 48;
pub const VPACK_SECTION_COUNT_V14: usize = 49;
pub const VPACK_SECTION_COUNT_V15: usize = 51;
pub const VPACK_SECTION_COUNT_V16: usize = 52;
pub const VPACK_SECTION_COUNT_V17: usize = 57;
pub const VPACK_SECTION_COUNT_V18: usize = 60;
pub const VPACK_SECTION_COUNT: usize = 65;
pub const VPACK_HEADER_BYTES_V2: usize = 772;
pub const VPACK_HEADER_BYTES_V3: usize = 792;
pub const VPACK_HEADER_BYTES_V4: usize = 860;
pub const VPACK_HEADER_BYTES_V5: usize = 880;
pub const VPACK_HEADER_BYTES_V6: usize = 896;
pub const VPACK_HEADER_BYTES_V7: usize = 916;
pub const VPACK_HEADER_BYTES_V8: usize = 996;
pub const VPACK_HEADER_BYTES_V9: usize = 1016;
pub const VPACK_HEADER_BYTES_V10: usize = 1096;
pub const VPACK_HEADER_BYTES_V11: usize = 1132;
pub const VPACK_HEADER_BYTES_V12: usize = 1152;
pub const VPACK_HEADER_BYTES_V13: usize = 1172;
pub const VPACK_HEADER_BYTES_V14: usize = 1188;
pub const VPACK_HEADER_BYTES_V15: usize = 1224;
pub const VPACK_HEADER_BYTES_V16: usize = 1240;
pub const VPACK_HEADER_BYTES_V17: usize = 1340;
pub const VPACK_HEADER_BYTES_V18: usize = 1392;
pub const VPACK_HEADER_BYTES: usize = 1492;

pub const MAX_CAVE_LAYERS: usize = 16;
pub const MAX_CAVE_WATER_GUARD_RADIUS: i32 = 32;
pub const MAX_UNDERGROUND_BIOMES: usize = 64;
pub const MAX_UNDERGROUND_FLOOR_DEPTH: u32 = 4;
pub const MAX_ORE_RULES: usize = 128;
pub const MAX_ORE_VEIN_SIZE: u32 = 64;
pub const MAX_ORE_PROXIMITY_RADIUS: u32 = 6;

pub const MAX_FLUID_ID: usize = 255;
// bit 0 = OCEAN_DEFAULT | bit 1 = EXTINGUISH_FIRE | bit 2 = DAMAGING | bit 3 = WAVE_ANIMATION
pub const FLUID_FLAG_OCEAN_DEFAULT: u32 = 1 << 0;
pub const FLUID_FLAG_EXTINGUISH_FIRE: u32 = 1 << 1;
pub const FLUID_FLAG_DAMAGING: u32 = 1 << 2;
pub const FLUID_FLAG_WAVE_ANIMATION: u32 = 1 << 3;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct FluidDefinition {
    pub absorption_rgb: [f32; 3],
    pub viscosity: f32,
    pub scattering_tint_and_alpha: [f32; 4],
    pub density: f32,
    pub flow_drag: f32,
    pub roughness: f32,
    pub ior: f32,
    pub emission_rgb: [f32; 3],
    // bit 0 = OCEAN_DEFAULT | bit 1 = EXTINGUISH_FIRE | bit 2 = DAMAGING | bit 3 = WAVE_ANIMATION
    pub flags: u32,
}

const _: () = assert!(core::mem::size_of::<FluidDefinition>() == 64);

pub fn default_water_fluid_definition() -> FluidDefinition {
    FluidDefinition {
        absorption_rgb: [0.42, 0.14, 0.06],
        viscosity: 0.05,
        scattering_tint_and_alpha: [0.06, 0.24, 0.34, 0.78],
        density: 1000.0,
        flow_drag: 0.35,
        roughness: 0.04,
        ior: 1.333,
        emission_rgb: [0.0, 0.0, 0.0],
        flags: FLUID_FLAG_OCEAN_DEFAULT | FLUID_FLAG_EXTINGUISH_FIRE | FLUID_FLAG_WAVE_ANIMATION,
    }
}

pub const STRUCTURE_CELL_SIZE: i32 = 16;
pub const MAX_STRUCTURE_EXTENT_XZ: u32 = 32;
pub const MAX_STRUCTURE_EXTENT_Y: u32 = 64;
pub const MAX_WFC_EXTENT_XZ: u32 = 128;
pub const MAX_WFC_EXTENT_Y: u32 = 64;
pub const STRUCTURE_KEY_CAPACITY: usize = 56;

pub const STRUCTURE_KIND_STATIC: u32 = 0;
pub const STRUCTURE_KIND_PROCEDURAL: u32 = 1;
pub const STRUCTURE_KIND_WFC: u32 = 2;

pub const STRUCTURE_EVENT_NONE: u32 = 0;
pub const STRUCTURE_EVENT_ON_SPAWN: u32 = 1 << 0;
pub const STRUCTURE_EVENT_ON_BROKEN: u32 = 1 << 1;
pub const STRUCTURE_EVENT_ON_REPLACED: u32 = 1 << 2;
pub const STRUCTURE_EVENT_ON_TICK: u32 = 1 << 3;

// bit 0 = RANDOM_YAW | bit 1 = CARVE_AIR | bit 2 = WEATHERING
pub const STRUCTURE_FLAG_RANDOM_YAW: u32 = 1 << 0;
pub const STRUCTURE_FLAG_CARVE_AIR: u32 = 1 << 1;
pub const STRUCTURE_FLAG_WEATHERING: u32 = 1 << 2;

// bits 2..3 de biome_tint = estilo (0 parado, 1 haste, 2 folhas, 3 pendente) | bits 4..7 = forca
pub const BLOCK_WIND_STYLE_SHIFT: u32 = 2;
pub const BLOCK_WIND_STYLE_MASK: u32 = 0x3;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BlockDefinition {
    pub mesh_template_index: u32,
    pub pbr_texture_index: u32,
    pub flags: u32,
    // bits 0..11 = camada | bits 12..17 = quadros - 1 | bits 18..28 = duracao em 10 ms | bit 29 = vai e volta | bit 30 = mistura
    pub albedo_faces: [u32; 6],
    pub rotation: u32,
    pub emitter_def_index: u32,
    pub base_opacity: f32,
    pub emission_color: [f32; 3],
    pub base_roughness: f32,
    pub base_metallic: f32,
    pub volume_absorption: f32,
    // bits 0..1 = tipo (0 nenhum, 1 grama, 2 folhagem) | bits 2..3 = estilo do vento | bits 4..7 = forca do vento | bits 8..13 = faces +X,-X,+Y,-Y,+Z,-Z
    pub biome_tint: u32,
    // 0 = sem mascara | n = camada de textura n - 1
    pub biome_tint_mask: u32,
}

impl BlockDefinition {
    pub fn face_texture_layer(&self, face_index: usize) -> u32 {
        texture_face_layer(self.albedo_faces[face_index])
    }

    pub fn moves_with_wind(&self) -> bool {
        (self.biome_tint >> BLOCK_WIND_STYLE_SHIFT) & BLOCK_WIND_STYLE_MASK != 0
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct PhysicsDefinition {
    pub flags: u32,
    pub friction: f32,
    pub restitution: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BlockBehaviorDefinition {
    // bit 0 = FUEL_CONSUMER | bit 1 = MODULATE_LIGHT
    pub flags: u32,
    pub fuel_capacity: f32,
    pub fuel_burn_rate_per_tick: f32,
    pub depleted_block_id: u32,
    pub tick_period: u32,
    pub min_light_scale: f32,
    pub low_fuel_threshold: f32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct LightEmitterDefinition {
    pub color: [f32; 3],
    pub intensity: f32,
    pub local_offset: [f32; 3],
    pub range: f32,
    pub direction: [f32; 3],
    // bits 0..3 = light_type | bits 4..15 = flags
    pub type_and_flags: u32,
    pub shape_params: [f32; 4],
    pub anim_params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct MeshTemplate {
    pub vertex_offset: u32,
    pub vertex_count: u32,
    pub triangle_offset: u32,
    pub triangle_count: u32,
    pub worst_case_tris: u32,
    pub flags: u32,
    pub uv_offset: u32,
    pub heavy_index: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct VmeshHeader {
    pub magic: [u8; 4],
    pub version: u32,
    pub lod_count: u32,
    pub meshlet_count: u32,
    pub vertex_count: u32,
    pub triangle_count: u32,
    pub flags: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SparseVoxelHeader {
    pub grid_dimension: u32,
    pub source_size_x: u32,
    pub source_size_y: u32,
    pub source_size_z: u32,
    pub palette_count: u32,
    pub occupied_count: u32,
    pub reserved_0: u32,
    pub reserved_1: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SparseTemplateDescriptor {
    pub bitmask_word_offset: u32,
    pub palette_offset: u32,
    pub color_offset: u32,
    pub palette_count: u32,
    pub source_size_x: u32,
    pub source_size_y: u32,
    pub source_size_z: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct HeavyTemplate {
    pub meshlet_base: u32,
    pub meshlet_count: u32,
    pub lod_info: u32,
    pub lod_error: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct TemplateMeshlet {
    pub vertex_offset: u32,
    pub vertex_count: u32,
    pub triangle_offset: u32,
    pub triangle_count: u32,
    pub uv_offset: u32,
    pub cull_mask: u32,
    pub center: [f32; 3],
    pub radius: f32,
    pub cone_axis_s8: u32,
    pub cone_cutoff: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct NoiseGraphHeader {
    pub op_start: u32,
    pub op_count: u32,
    pub seed_salt: u32,
    pub default_value: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct NoiseNodeOp {
    pub kind: u32,
    pub sub_op: u32,
    pub dst_reg: u32,
    pub src_a: u32,
    pub src_b: u32,
    pub src_c: u32,
    pub jump_if_false: u32,
    pub seed_offset: u32,
    pub noise_type: u32,
    pub octaves: u32,
    pub param0: f32,
    pub param1: f32,
    pub param2: f32,
    pub param3: f32,
    pub extra0: u32,
    pub extra1: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ColumnTileSample {
    // bits 0..15 = height | bits 16..31 = biome_index
    pub packed_height_biome: u32,
    pub raw_height: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct BiomeGlobals {
    pub offset_mundial: [f32; 2],
    pub semente: u32,
    pub num_biomas: u32,
    pub num_camadas_total: u32,
    pub forca_distorcao: f32,
    pub limiar_transicao: f32,
    pub frequencia_temperatura: f32,
    pub frequencia_umidade: f32,
    pub num_graphs: u32,
    pub terrain_graph_id: u32,
    pub erosion_graph_id: u32,
    pub temperature_graph_id: u32,
    pub humidity_graph_id: u32,
    pub sea_level: f32,
    pub lapse_rate: f32,
    pub height_scale: f32,
    pub cliff_slope_threshold: f32,
    pub graph_headers_address: u64,
    pub graph_ops_address: u64,
    pub column_tiles_address: u64,
    pub hydrology_table_address: u64,
    pub hydrology_table_meta: [u32; 2],
}

const _: () = assert!(core::mem::size_of::<BiomeGlobals>() == 112);

impl Default for BiomeGlobals {
    fn default() -> Self {
        Self {
            offset_mundial: [0.0, 0.0],
            semente: 0,
            num_biomas: 0,
            num_camadas_total: 0,
            forca_distorcao: 0.0,
            limiar_transicao: 0.0,
            frequencia_temperatura: 0.0,
            frequencia_umidade: 0.0,
            num_graphs: 0,
            terrain_graph_id: NOISE_GRAPH_INVALID_ID,
            erosion_graph_id: NOISE_GRAPH_INVALID_ID,
            temperature_graph_id: NOISE_GRAPH_INVALID_ID,
            humidity_graph_id: NOISE_GRAPH_INVALID_ID,
            sea_level: BIOME_DEFAULT_SEA_LEVEL,
            lapse_rate: BIOME_DEFAULT_LAPSE_RATE,
            height_scale: BIOME_DEFAULT_HEIGHT_SCALE,
            cliff_slope_threshold: BIOME_DEFAULT_CLIFF_SLOPE_THRESHOLD,
            graph_headers_address: 0,
            graph_ops_address: 0,
            column_tiles_address: 0,
            hydrology_table_address: 0,
            hydrology_table_meta: [0, 0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BiomeDefinition {
    pub centro_climatico: [f32; 2],
    pub altura_base: f32,
    pub bloco_superficie: u32,
    pub bloco_subsuperficie: u32,
    pub bloco_profundo: u32,
    pub profundidade_subsuperficie: u32,
    pub layer_start: u32,
    pub layer_count: u32,
    // bit 0 = permitePlantas | bit 1 = subterraneo
    pub flags: u32,
    pub plant_block_id: u32,
    // bits [0..16) = first_structure_entry | bits [16..32) = structure_entry_count
    pub packed_structures: u32,
    pub generator_type_id: u32,
    pub custom_params_size: u32,
    pub custom_params_address: u64,
    pub altura_ideal: f32,
    pub peso_altura: f32,
    pub cave_depth_range: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct WorldgenProbeGlobals {
    pub request_address: u64,
    pub result_address: u64,
    pub count: u32,
    pub padding: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BiomeNoiseLayer {
    pub amplitude: f32,
    pub frequencia: f32,
    pub oitavas: u32,
    pub tipo: u32,
    pub operacao: u32,
    pub padding: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct TextureMipLevelInfo {
    pub width: u32,
    pub height: u32,
    pub offset: u64,
    pub size: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextureMipChain {
    pub pixels: Vec<u8>,
    pub levels: [TextureMipLevelInfo; TEXTURE_MIP_LEVELS_CAP],
    pub level_count: u32,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    pub total_bytes: u64,
    pub mip0_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct StructureDefinition {
    pub kind: u32,
    pub flags: u32,
    pub event_mask: u32,
    pub tick_interval_ms: u32,
    pub size: [u32; 3],
    pub anchor_offset: [i32; 3],
    pub voxel_offset: u32,
    pub palette_offset: u32,
    pub palette_count: u32,
    pub param_offset: u32,
    pub param_count: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BiomeStructureEntry {
    pub structure_index: u32,
    pub spawn_chance_per_mille: u32,
    pub min_terrain_y: i32,
    pub max_terrain_y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct StampChunkJob {
    pub batch_chunk_index: u32,
    pub mirror_ring_slot: i32,
    pub first_edit: u32,
    pub edit_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct CoarseStampJob {
    pub storage_slot_index: u32,
    pub first_cell: u32,
    pub cell_count: u32,
    pub padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct StructurePaletteEntry {
    pub key: [u8; STRUCTURE_KEY_CAPACITY],
    pub key_length: u32,
    pub block_id: u32,
}

impl Default for StructurePaletteEntry {
    fn default() -> Self {
        Self {
            key: [0; STRUCTURE_KEY_CAPACITY],
            key_length: 0,
            block_id: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct StructureParam {
    pub key: [u8; STRUCTURE_KEY_CAPACITY],
    pub key_length: u32,
    pub value: f32,
}

impl Default for StructureParam {
    fn default() -> Self {
        Self {
            key: [0; STRUCTURE_KEY_CAPACITY],
            key_length: 0,
            value: 0.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct UndergroundGlobals {
    pub cave_config_address: u64,
    pub cave_layers_address: u64,
    pub underground_climate_address: u64,
    pub underground_biomes_address: u64,
    pub underground_surface_filters_address: u64,
    pub ore_rules_address: u64,
    pub ore_host_blocks_address: u64,
    pub ore_replace_pairs_address: u64,
    pub ore_biome_chances_address: u64,
    pub ore_proximity_rules_address: u64,
    pub ore_proximity_blocks_address: u64,
    pub cave_layer_count: u32,
    pub underground_biome_count: u32,
    pub ore_rule_count: u32,
    pub surface_biome_count: u32,
    pub cave_graph_id: u32,
    pub cave_graph_mode: u32,
    pub cave_graph_threshold: f32,
    // bit 0 = caves enabled | bit 1 = underground biomes enabled | bit 2 = ores enabled
    pub flags: u32,
    pub reserved: [u32; 2],
}

impl Default for UndergroundGlobals {
    fn default() -> Self {
        Self {
            cave_config_address: 0,
            cave_layers_address: 0,
            underground_climate_address: 0,
            underground_biomes_address: 0,
            underground_surface_filters_address: 0,
            ore_rules_address: 0,
            ore_host_blocks_address: 0,
            ore_replace_pairs_address: 0,
            ore_biome_chances_address: 0,
            ore_proximity_rules_address: 0,
            ore_proximity_blocks_address: 0,
            cave_layer_count: 0,
            underground_biome_count: 0,
            ore_rule_count: 0,
            surface_biome_count: 0,
            cave_graph_id: NOISE_GRAPH_INVALID_ID,
            cave_graph_mode: 0,
            cave_graph_threshold: 0.5,
            flags: 0,
            reserved: [0; 2],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct CaveConfigGpu {
    // bit 0 = enabled
    pub flags: u32,
    pub world_floor: i32,
    pub maximum_depth: i32,
    pub minimum_roof: i32,
    pub sea_margin: i32,
    pub water_guard_radius: i32,
    pub entrance_noise_type: u32,
    pub entrance_octaves: u32,
    pub entrance_frequency: f32,
    pub entrance_start: f32,
    pub entrance_full: f32,
    pub entrance_seed_offset: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct CaveLayerGpu {
    pub kind: u32,
    // bit 0 = layer enabled
    pub flags: u32,
    pub noise_type: u32,
    pub fractal_type: u32,
    pub octaves: u32,
    pub seed_offset: u32,
    pub depth_min: i32,
    pub depth_max: i32,
    pub altitude_min: i32,
    pub altitude_max: i32,
    pub frequency: f32,
    pub vertical_stretch: f32,
    pub threshold: f32,
    pub deep_widening: f32,
    pub lacunarity: f32,
    pub gain: f32,
    pub warp_amplitude: f32,
    pub warp_frequency: f32,
    pub reserved: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct UndergroundClimateGpu {
    pub temperature_frequency: f32,
    pub humidity_frequency: f32,
    pub weirdness_frequency: f32,
    pub vertical_scale: f32,
    pub noise_type: u32,
    pub octaves: u32,
    pub temperature_graph_id: u32,
    pub humidity_graph_id: u32,
    pub weirdness_graph_id: u32,
    pub seed_offset: u32,
    pub flags: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct UndergroundBiomeGpu {
    pub biome_index: u32,
    // bit 0 = enabled | bit 1 = carving allowed
    pub flags: u32,
    pub depth_min: i32,
    pub depth_max: i32,
    pub altitude_min: i32,
    pub altitude_max: i32,
    pub climate_target: [f32; 3],
    pub climate_weight: f32,
    pub deep_block: u32,
    pub floor_block: u32,
    pub subsurface_block: u32,
    pub wall_block: u32,
    pub ceiling_block: u32,
    pub floor_depth: u32,
    pub cave_width_scale: f32,
    pub surface_filter_first: u32,
    pub surface_filter_count: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct OreRuleGpu {
    pub identity_hash: u32,
    pub default_block_id: u32,
    // bit 0 = triangular distribution | bit 1 = uses climate bounds
    pub flags: u32,
    pub vein_shape: u32,
    pub air_exposure_mode: u32,
    pub altitude_min: i32,
    pub altitude_max: i32,
    pub depth_min: i32,
    pub depth_max: i32,
    pub distribution_peak: i32,
    pub vein_size_min: u32,
    pub vein_size_max: u32,
    pub veins_per_chunk: f32,
    pub chance: f32,
    pub air_exposure_discard_chance: f32,
    pub temperature_min: f32,
    pub temperature_max: f32,
    pub humidity_min: f32,
    pub humidity_max: f32,
    pub host_first: u32,
    pub host_count: u32,
    pub replace_first: u32,
    pub replace_count: u32,
    pub biome_chance_first: u32,
    pub biome_chance_count: u32,
    pub avoid_first: u32,
    pub avoid_count: u32,
    pub near_first: u32,
    pub near_count: u32,
    pub priority: i32,
    pub reserved: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct OreReplacePair {
    pub host_block_id: u32,
    pub ore_block_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct OreBiomeChance {
    pub biome_index: u32,
    pub multiplier: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct OreProximityRule {
    pub block_first: u32,
    pub block_count: u32,
    pub radius: u32,
    // bit 0 = matches hydrological water
    pub flags: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn binary_struct_layouts_match_vpack_abi() {
        assert_eq!(size_of::<BlockDefinition>(), 80);
        assert_eq!(offset_of!(BlockDefinition, albedo_faces), 12);
        assert_eq!(offset_of!(BlockDefinition, emitter_def_index), 40);
        assert_eq!(offset_of!(BlockDefinition, emission_color), 48);
        assert_eq!(size_of::<PhysicsDefinition>(), 12);
        assert_eq!(size_of::<BlockBehaviorDefinition>(), 32);
        assert_eq!(size_of::<LightEmitterDefinition>(), 80);
        assert_eq!(size_of::<MeshTemplate>(), 32);
        assert_eq!(size_of::<VmeshHeader>(), 32);
        assert_eq!(size_of::<SparseVoxelHeader>(), 32);
        assert_eq!(size_of::<SparseTemplateDescriptor>(), 32);
        assert_eq!(size_of::<HeavyTemplate>(), 16);
        assert_eq!(size_of::<TemplateMeshlet>(), 48);
        assert_eq!(size_of::<NoiseGraphHeader>(), 16);
        assert_eq!(size_of::<NoiseNodeOp>(), 64);
        assert_eq!(size_of::<ColumnTileSample>(), 8);
        assert_eq!(size_of::<BiomeGlobals>(), 112);
        assert_eq!(size_of::<FluidDefinition>(), 64);
        assert_eq!(offset_of!(BiomeGlobals, num_graphs), 36);
        assert_eq!(offset_of!(BiomeGlobals, sea_level), 56);
        assert_eq!(offset_of!(BiomeGlobals, graph_headers_address), 72);
        assert_eq!(offset_of!(BiomeGlobals, graph_ops_address), 80);
        assert_eq!(offset_of!(BiomeGlobals, column_tiles_address), 88);
        assert_eq!(size_of::<BiomeDefinition>(), 80);
        assert_eq!(offset_of!(BiomeDefinition, plant_block_id), 40);
        assert_eq!(offset_of!(BiomeDefinition, packed_structures), 44);
        assert_eq!(offset_of!(BiomeDefinition, generator_type_id), 48);
        assert_eq!(offset_of!(BiomeDefinition, custom_params_size), 52);
        assert_eq!(offset_of!(BiomeDefinition, custom_params_address), 56);
        assert_eq!(offset_of!(BiomeDefinition, altura_ideal), 64);
        assert_eq!(offset_of!(BiomeDefinition, peso_altura), 68);
        assert_eq!(size_of::<WorldgenProbeGlobals>(), 32);
        assert_eq!(size_of::<BiomeNoiseLayer>(), 32);
        assert_eq!(size_of::<TextureMipLevelInfo>(), 24);
        assert_eq!(size_of::<StructureDefinition>(), 64);
        assert_eq!(size_of::<BiomeStructureEntry>(), 16);
        assert_eq!(size_of::<StampChunkJob>(), 16);
        assert_eq!(size_of::<CoarseStampJob>(), 16);
        assert_eq!(size_of::<StructurePaletteEntry>(), 64);
        assert_eq!(size_of::<StructureParam>(), 64);
        assert_eq!(size_of::<UndergroundGlobals>(), 128);
        assert_eq!(size_of::<CaveConfigGpu>(), 48);
        assert_eq!(size_of::<CaveLayerGpu>(), 80);
        assert_eq!(size_of::<UndergroundClimateGpu>(), 48);
        assert_eq!(size_of::<UndergroundBiomeGpu>(), 80);
        assert_eq!(size_of::<OreRuleGpu>(), 128);
        assert_eq!(size_of::<OreReplacePair>(), 8);
        assert_eq!(size_of::<OreBiomeChance>(), 8);
        assert_eq!(size_of::<OreProximityRule>(), 16);
    }
}
