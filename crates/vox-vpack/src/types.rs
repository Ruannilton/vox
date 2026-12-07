use bytemuck::{Pod, Zeroable};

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

pub const PHYSICS_FLAG_BLOCKING: u32 = 1;
pub const PHYSICS_FLAG_HITTABLE: u32 = 2;
pub const PHYSICS_FLAG_CLIMBABLE: u32 = 4;
pub const PHYSICS_FLAG_LIQUID: u32 = 8;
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

pub const BIOME_MIN_HEIGHT: f32 = 1.0;
pub const BIOME_MAX_HEIGHT: f32 = 32767.0;

pub const VMOD_MAGIC: [u8; 4] = *b"VMOD";
pub const VMOD_VERSION: u32 = 1;

pub const VPCK_MAGIC: [u8; 4] = *b"VPCK";
pub const VPCK_VERSION_V2: u32 = 2;
pub const VPCK_VERSION_V3: u32 = 3;
pub const VPCK_VERSION: u32 = 4;

pub const TEXTURE_MIP_LEVELS_CAP: usize = 9;
pub const VPACK_SECTION_COUNT_V2: usize = 27;
pub const VPACK_SECTION_COUNT_V3: usize = 28;
pub const VPACK_SECTION_COUNT: usize = 32;
pub const VPACK_HEADER_BYTES_V2: usize = 772;
pub const VPACK_HEADER_BYTES_V3: usize = 792;
pub const VPACK_HEADER_BYTES: usize = 860;

pub const STRUCTURE_CELL_SIZE: i32 = 16;
pub const MAX_STRUCTURE_EXTENT_XZ: u32 = 32;
pub const MAX_STRUCTURE_EXTENT_Y: u32 = 64;
pub const STRUCTURE_KEY_CAPACITY: usize = 56;

pub const STRUCTURE_KIND_STATIC: u32 = 0;
pub const STRUCTURE_KIND_PROCEDURAL: u32 = 1;

pub const STRUCTURE_EVENT_NONE: u32 = 0;
pub const STRUCTURE_EVENT_ON_SPAWN: u32 = 1 << 0;
pub const STRUCTURE_EVENT_ON_BROKEN: u32 = 1 << 1;
pub const STRUCTURE_EVENT_ON_REPLACED: u32 = 1 << 2;
pub const STRUCTURE_EVENT_ON_TICK: u32 = 1 << 3;

pub const STRUCTURE_FLAG_RANDOM_YAW: u32 = 1 << 0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BlockDefinition {
    pub mesh_template_index: u32,
    pub pbr_texture_index: u32,
    pub flags: u32,
    pub albedo_faces: [u32; 6],
    pub rotation: u32,
    pub emitter_def_index: u32,
    pub padding_3: u32,
    pub emission_color: [f32; 3],
    pub base_roughness: f32,
    pub base_metallic: f32,
    pub padding_4: u32,
    pub padding_5: u32,
    pub padding_6: u32,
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
pub struct BiomeGlobals {
    pub offset_mundial: [f32; 2],
    pub semente: u32,
    pub num_biomas: u32,
    pub num_camadas_total: u32,
    pub forca_distorcao: f32,
    pub limiar_transicao: f32,
    pub frequencia_temperatura: f32,
    pub frequencia_umidade: f32,
    pub padding: [u32; 3],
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
    // bit 0 = permitePlantas
    pub flags: u32,
    pub plant_block_id: u32,
    // bits [0..16) = first_structure_entry | bits [16..32) = structure_entry_count
    pub packed_structures: u32,
    pub generator_type_id: u32,
    pub custom_params_size: u32,
    pub custom_params_address: u64,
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
        assert_eq!(size_of::<LightEmitterDefinition>(), 80);
        assert_eq!(size_of::<MeshTemplate>(), 32);
        assert_eq!(size_of::<VmeshHeader>(), 32);
        assert_eq!(size_of::<SparseVoxelHeader>(), 32);
        assert_eq!(size_of::<SparseTemplateDescriptor>(), 32);
        assert_eq!(size_of::<HeavyTemplate>(), 16);
        assert_eq!(size_of::<TemplateMeshlet>(), 48);
        assert_eq!(size_of::<BiomeGlobals>(), 48);
        assert_eq!(size_of::<BiomeDefinition>(), 64);
        assert_eq!(offset_of!(BiomeDefinition, plant_block_id), 40);
        assert_eq!(offset_of!(BiomeDefinition, packed_structures), 44);
        assert_eq!(offset_of!(BiomeDefinition, generator_type_id), 48);
        assert_eq!(offset_of!(BiomeDefinition, custom_params_size), 52);
        assert_eq!(offset_of!(BiomeDefinition, custom_params_address), 56);
        assert_eq!(size_of::<WorldgenProbeGlobals>(), 32);
        assert_eq!(size_of::<BiomeNoiseLayer>(), 32);
        assert_eq!(size_of::<TextureMipLevelInfo>(), 24);
        assert_eq!(size_of::<StructureDefinition>(), 64);
        assert_eq!(size_of::<BiomeStructureEntry>(), 16);
        assert_eq!(size_of::<StampChunkJob>(), 16);
        assert_eq!(size_of::<CoarseStampJob>(), 16);
        assert_eq!(size_of::<StructurePaletteEntry>(), 64);
        assert_eq!(size_of::<StructureParam>(), 64);
    }
}
