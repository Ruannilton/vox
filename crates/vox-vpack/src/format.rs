use core::mem::size_of;

use bytemuck::Pod;
use thiserror::Error;

use crate::audio::VpackAudio;
use crate::noise_graph::{
    CompiledNoiseGraphs, NoiseGraphCompileError, NoiseGraphDocument, compile_noise_graphs,
};
use crate::types::{
    BiomeDefinition, BiomeGlobals, BiomeNoiseLayer, BiomeStructureEntry, BlockBehaviorDefinition,
    BlockDefinition, FluidDefinition, HeavyTemplate, LightEmitterDefinition, MAX_BLOCK_ID,
    MeshTemplate, PhysicsDefinition, STRUCTURE_KEY_CAPACITY, SparseTemplateDescriptor,
    StructureDefinition, StructurePaletteEntry, StructureParam, TEXTURE_MIP_LEVELS_CAP,
    TemplateMeshlet, TextureMipChain, TextureMipLevelInfo, VPACK_HEADER_BYTES,
    VPACK_HEADER_BYTES_V2, VPACK_HEADER_BYTES_V3, VPACK_HEADER_BYTES_V4, VPACK_HEADER_BYTES_V5,
    VPACK_HEADER_BYTES_V6, VPACK_HEADER_BYTES_V7, VPACK_HEADER_BYTES_V8, VPACK_HEADER_BYTES_V9,
    VPACK_HEADER_BYTES_V10, VPACK_HEADER_BYTES_V11, VPACK_HEADER_BYTES_V12, VPACK_HEADER_BYTES_V13,
    VPACK_HEADER_BYTES_V14, VPACK_HEADER_BYTES_V15, VPACK_HEADER_BYTES_V16,
    VPACK_HEADER_BYTES_V17, VPACK_HEADER_BYTES_V18, VPACK_SECTION_COUNT, VPACK_SECTION_COUNT_V2, VPACK_SECTION_COUNT_V3,
    VPACK_SECTION_COUNT_V4, VPACK_SECTION_COUNT_V5, VPACK_SECTION_COUNT_V6, VPACK_SECTION_COUNT_V7,
    VPACK_SECTION_COUNT_V8, VPACK_SECTION_COUNT_V9, VPACK_SECTION_COUNT_V10,
    VPACK_SECTION_COUNT_V11, VPACK_SECTION_COUNT_V12, VPACK_SECTION_COUNT_V13,
    VPACK_SECTION_COUNT_V14, VPACK_SECTION_COUNT_V15, VPACK_SECTION_COUNT_V16,
    VPACK_SECTION_COUNT_V17, VPACK_SECTION_COUNT_V18, VPCK_MAGIC, VPCK_VERSION, VPCK_VERSION_V2, VPCK_VERSION_V3,
    VPCK_VERSION_V4, VPCK_VERSION_V5, VPCK_VERSION_V6, VPCK_VERSION_V7, VPCK_VERSION_V8,
    VPCK_VERSION_V9, VPCK_VERSION_V10, VPCK_VERSION_V11, VPCK_VERSION_V12, VPCK_VERSION_V13,
    VPCK_VERSION_V14, VPCK_VERSION_V15, VPCK_VERSION_V16, VPCK_VERSION_V17,
    VPCK_VERSION_V18,
};
use crate::vmod::has_wasm_magic;

const TEXTURE_MIP_FNV1A_OFFSET_BASIS: u64 = 0xCBF2_9CE4_8422_2325;
const TEXTURE_MIP_FNV1A_PRIME: u64 = 0x0000_0100_0000_01B3;

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VpackSectionId {
    ModManifests = 0,
    BlockNames = 1,
    BlockRegistry = 2,
    BlockPhysics = 3,
    MeshTemplates = 4,
    HeavyTemplates = 5,
    TemplateMeshlets = 6,
    TemplateVertices = 7,
    TemplateColors = 8,
    TemplateTriangles = 9,
    TemplateUvs = 10,
    SparseDescriptors = 11,
    SparseBitmasks = 12,
    SparsePalettes = 13,
    SparseColors = 14,
    LightEmitters = 15,
    BiomeGlobals = 16,
    BiomeDefinitions = 17,
    BiomeNoiseLayers = 18,
    TextureMipsRgba8 = 19,
    StructureDefinitions = 20,
    StructureNames = 21,
    StructureHandlers = 22,
    StructureVoxels = 23,
    StructurePaletteEntries = 24,
    StructureParams = 25,
    BiomeStructures = 26,
    WasmModules = 27,
    WorldgenModules = 28,
    WorldgenConfig = 29,
    BiomeGenerators = 30,
    BiomeCustomParams = 31,
    WorldgenGraphs = 32,
    BlockBehaviors = 33,
    EcsWasmModules = 34,
    BlockTags = 35,
    MobSpecies = 36,
    MobRigs = 37,
    BlockbenchModels = 38,
    EntityPrefabs = 39,
    MobTags = 40,
    StructureTags = 41,
    BlockRules = 42,
    WorldTickers = 43,
    FluidNames = 44,
    FluidDefinitions = 45,
    WfcRules = 46,
    VegetationRules = 47,
    BiomeNames = 48,
    BiomeProperties = 49,
    ParticleEffects = 50,
    StructureProperties = 51,
    UiScreens = 52,
    UiStyles = 53,
    UiPatches = 54,
    UiTextures = 55,
    UiFonts = 56,
    CaveConfig = 57,
    UndergroundBiomes = 58,
    OreRules = 59,
    SoundEvents = 60,
    AcousticMaterials = 61,
    SoundPatches = 62,
    AudioZones = 63,
    SoundAssets = 64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VpackSection {
    pub offset: u64,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VpackHeader {
    pub magic: [u8; 4],
    pub version: u32,
    pub flags: u32,
    pub payload_crc32: u32,
    pub total_size: u64,
    pub mod_count: u32,
    pub block_count: u32,
    pub template_count: u32,
    pub heavy_template_count: u32,
    pub meshlet_count: u32,
    pub vertex_count: u32,
    pub triangle_count: u32,
    pub uv_count: u32,
    pub sparse_bitmask_word_count: u32,
    pub sparse_palette_count: u32,
    pub sparse_color_count: u32,
    pub emitter_count: u32,
    pub biome_count: u32,
    pub biome_layer_count: u32,
    pub structure_count: u32,
    pub structure_voxel_count: u32,
    pub structure_palette_count: u32,
    pub structure_param_count: u32,
    pub biome_structure_count: u32,
    pub wasm_module_count: u32,
    pub worldgen_module_count: u32,
    pub worldgen_graph_count: u32,
    pub ecs_wasm_module_count: u32,
    pub block_tag_count: u32,
    pub mob_species_count: u32,
    pub mob_rig_count: u32,
    pub blockbench_model_count: u32,
    pub entity_prefab_count: u32,
    pub mob_tag_count: u32,
    pub structure_tag_count: u32,
    pub block_rule_count: u32,
    pub world_ticker_count: u32,
    pub fluid_count: u32,
    pub wfc_rules_count: u32,
    pub vegetation_rule_count: u32,
    pub particle_effect_count: u32,
    pub ui_screen_count: u32,
    pub ui_style_count: u32,
    pub ui_patch_count: u32,
    pub ui_texture_count: u32,
    pub ui_font_count: u32,
    pub ore_rule_count: u32,
    pub sound_event_count: u32,
    pub acoustic_material_count: u32,
    pub sound_patch_count: u32,
    pub audio_zone_count: u32,
    pub sound_asset_count: u32,
    pub texture_width: u32,
    pub texture_height: u32,
    pub texture_layers: u32,
    pub texture_mip_levels: u32,
    pub texture_total_bytes: u64,
    pub texture_mip_levels_info: [TextureMipLevelInfo; TEXTURE_MIP_LEVELS_CAP],
    pub sections: [VpackSection; VPACK_SECTION_COUNT],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackModInfo {
    pub mod_id: String,
    pub mod_version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackWasmModule {
    pub handler_name: String,
    pub wasm_bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackEcsWasmModule {
    pub mod_id: String,
    pub module_name: String,
    pub wasm_bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackWorldgenModule {
    pub module_name: String,
    pub slang_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackWorldgenGraph {
    pub graph_name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackBlockTag {
    pub tag_name: String,
    pub block_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackMobSpecies {
    pub species_name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackMobRig {
    pub rig_name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackBlockbenchModel {
    pub model_name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackMobTag {
    pub tag_name: String,
    pub species_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackStructureTag {
    pub tag_name: String,
    pub structure_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackWfcRules {
    pub structure_name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackBiomeProperties {
    pub name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackParticleEffect {
    pub name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackStructureProperties {
    pub name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackUiScreen {
    pub name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackUiStyle {
    pub name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackUiPatch {
    pub name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackUiTexture {
    pub name: String,
    pub png_bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackUiFont {
    pub name: String,
    pub font_bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackVegetationRule {
    pub species_name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackOreRule {
    pub ore_name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackBlockRule {
    pub block_name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackWorldTicker {
    pub ticker_name: String,
    pub json_source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VpackEntityPrefab {
    pub target_kind: u8,
    pub target_id: u32,
    pub component_name: String,
    pub raw_bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VpackWorldgenConfig {
    pub pipeline_name: String,
    pub default_biome_generator: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VpackData {
    pub mods: Vec<VpackModInfo>,
    pub block_names: Vec<String>,
    pub block_registry: Vec<BlockDefinition>,
    pub block_physics: Vec<PhysicsDefinition>,
    pub block_behaviors: Vec<BlockBehaviorDefinition>,
    pub block_tags: Vec<VpackBlockTag>,
    pub mob_species: Vec<VpackMobSpecies>,
    pub mob_rigs: Vec<VpackMobRig>,
    pub blockbench_models: Vec<VpackBlockbenchModel>,
    pub mesh_templates: Vec<MeshTemplate>,
    pub heavy_templates: Vec<HeavyTemplate>,
    pub template_meshlets: Vec<TemplateMeshlet>,
    pub template_vertices: Vec<[f32; 4]>,
    pub template_colors: Vec<u32>,
    pub template_triangles: Vec<u32>,
    pub template_uvs: Vec<[f32; 2]>,
    pub sparse_descriptors: Vec<SparseTemplateDescriptor>,
    pub sparse_bitmasks: Vec<u32>,
    pub sparse_palettes: Vec<u32>,
    pub sparse_colors: Vec<u8>,
    pub emitter_definitions: Vec<LightEmitterDefinition>,
    pub biome_globals: BiomeGlobals,
    pub biome_definitions: Vec<BiomeDefinition>,
    pub biome_noise_layers: Vec<BiomeNoiseLayer>,
    pub texture_mip_chain: TextureMipChain,
    pub structure_definitions: Vec<StructureDefinition>,
    pub structure_names: Vec<String>,
    pub structure_handlers: Vec<String>,
    pub structure_voxels: Vec<u32>,
    pub structure_palette_entries: Vec<StructurePaletteEntry>,
    pub structure_params: Vec<StructureParam>,
    pub biome_structures: Vec<BiomeStructureEntry>,
    pub wasm_modules: Vec<VpackWasmModule>,
    pub worldgen_modules: Vec<VpackWorldgenModule>,
    pub worldgen_config: VpackWorldgenConfig,
    pub biome_generators: Vec<String>,
    pub biome_names: Vec<String>,
    pub biome_custom_params: Vec<u8>,
    pub worldgen_graphs: Vec<VpackWorldgenGraph>,
    pub ecs_wasm_modules: Vec<VpackEcsWasmModule>,
    pub entity_prefabs: Vec<VpackEntityPrefab>,
    pub mob_tags: Vec<VpackMobTag>,
    pub structure_tags: Vec<VpackStructureTag>,
    pub block_rules: Vec<VpackBlockRule>,
    pub world_tickers: Vec<VpackWorldTicker>,
    pub wfc_rules: Vec<VpackWfcRules>,
    pub vegetation_rules: Vec<VpackVegetationRule>,
    pub biome_properties: Vec<VpackBiomeProperties>,
    pub particle_effects: Vec<VpackParticleEffect>,
    pub structure_properties: Vec<VpackStructureProperties>,
    pub ui_screens: Vec<VpackUiScreen>,
    pub ui_styles: Vec<VpackUiStyle>,
    pub ui_patches: Vec<VpackUiPatch>,
    pub ui_textures: Vec<VpackUiTexture>,
    pub ui_fonts: Vec<VpackUiFont>,
    pub cave_config_json: String,
    pub underground_biomes_json: String,
    pub ore_rules: Vec<VpackOreRule>,
    pub audio: VpackAudio,
    pub fluid_names: Vec<String>,
    pub fluid_definitions: Vec<FluidDefinition>,
}

impl VpackData {
    pub fn compile_noise_graphs(&self) -> Result<CompiledNoiseGraphs, NoiseGraphCompileError> {
        let mut documents = Vec::with_capacity(self.worldgen_graphs.len());
        for graph in &self.worldgen_graphs {
            let mut document: NoiseGraphDocument = serde_json::from_str(&graph.json_source)
                .map_err(|error| NoiseGraphCompileError::InvalidJson {
                    graph_id: graph.graph_name.clone(),
                    message: error.to_string(),
                })?;
            document.id = graph.graph_name.clone();
            documents.push(document);
        }
        compile_noise_graphs(&documents)
    }
}

#[derive(Debug, Error)]
pub enum VpackError {
    #[error("arquivo .vpack truncado (menor que o header de {expected} bytes)")]
    TruncatedHeader { expected: usize },
    #[error("magic .vpack invalido: {found:?}")]
    InvalidMagic { found: [u8; 4] },
    #[error("versao .vpack nao suportada: {found} (esperado {expected})")]
    UnsupportedVersion { found: u32, expected: u32 },
    #[error("tamanho .vpack divergente: arquivo={actual} header={declared}")]
    SizeMismatch { actual: usize, declared: u64 },
    #[error("CRC32 .vpack invalido: calculado=0x{computed:08X} esperado=0x{expected:08X}")]
    CrcMismatch { computed: u32, expected: u32 },
    #[error("block_count invalido no .vpack: {count}")]
    InvalidBlockCount { count: u32 },
    #[error("texture_mip_levels invalido no .vpack: {levels}")]
    InvalidMipLevels { levels: u32 },
    #[error("secao {section_index} fora dos limites do .vpack")]
    SectionOutOfBounds { section_index: usize },
    #[error("tamanho de secao inconsistente com os contadores do header .vpack")]
    SectionSizeMismatch,
    #[error("tabela de strings truncada ou fora dos limites no .vpack")]
    MalformedStringTable,
    #[error("UTF-8 invalido na tabela de strings do .vpack")]
    InvalidUtf8,
    #[error("secao de modulos wasm malformada ou com magic invalido no .vpack")]
    MalformedWasmTable,
    #[error("secao de prefabs de entidade malformada no .vpack")]
    MalformedEntityPrefabTable,
}

struct ByteCursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N], VpackError> {
        let end = self
            .offset
            .checked_add(N)
            .ok_or(VpackError::TruncatedHeader {
                expected: VPACK_HEADER_BYTES,
            })?;
        if end > self.bytes.len() {
            return Err(VpackError::TruncatedHeader {
                expected: VPACK_HEADER_BYTES,
            });
        }
        let mut output = [0u8; N];
        output.copy_from_slice(&self.bytes[self.offset..end]);
        self.offset = end;
        Ok(output)
    }

    fn read_u32(&mut self) -> Result<u32, VpackError> {
        Ok(u32::from_le_bytes(self.read_array::<4>()?))
    }

    fn read_u64(&mut self) -> Result<u64, VpackError> {
        Ok(u64::from_le_bytes(self.read_array::<8>()?))
    }
}

pub fn decode_vpack_header(raw_bytes: &[u8]) -> Result<VpackHeader, VpackError> {
    if raw_bytes.len() < VPACK_HEADER_BYTES_V2 {
        return Err(VpackError::TruncatedHeader {
            expected: VPACK_HEADER_BYTES,
        });
    }

    let declared_version = read_u32_le_at(raw_bytes, 4).ok_or(VpackError::TruncatedHeader {
        expected: VPACK_HEADER_BYTES,
    })?;
    let (
        header_bytes,
        section_count,
        has_wasm_field,
        has_worldgen_field,
        has_worldgen_graph_field,
        has_ecs_wasm_field,
        has_mob_fields,
        has_entity_prefabs_field,
        has_v10_fields,
        has_v11_fields,
        has_v12_fields,
        has_v13_fields,
        has_v15_fields,
    ) = match declared_version {
        VPCK_VERSION_V2 => (
            VPACK_HEADER_BYTES_V2,
            VPACK_SECTION_COUNT_V2,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V3 => (
            VPACK_HEADER_BYTES_V3,
            VPACK_SECTION_COUNT_V3,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V4 => (
            VPACK_HEADER_BYTES_V4,
            VPACK_SECTION_COUNT_V4,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V5 => (
            VPACK_HEADER_BYTES_V5,
            VPACK_SECTION_COUNT_V5,
            true,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V6 => (
            VPACK_HEADER_BYTES_V6,
            VPACK_SECTION_COUNT_V6,
            true,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V7 => (
            VPACK_HEADER_BYTES_V7,
            VPACK_SECTION_COUNT_V7,
            true,
            true,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V8 => (
            VPACK_HEADER_BYTES_V8,
            VPACK_SECTION_COUNT_V8,
            true,
            true,
            true,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V9 => (
            VPACK_HEADER_BYTES_V9,
            VPACK_SECTION_COUNT_V9,
            true,
            true,
            true,
            true,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V10 => (
            VPACK_HEADER_BYTES_V10,
            VPACK_SECTION_COUNT_V10,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            false,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V11 => (
            VPACK_HEADER_BYTES_V11,
            VPACK_SECTION_COUNT_V11,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            false,
            false,
            false,
        ),
        VPCK_VERSION_V12 => (
            VPACK_HEADER_BYTES_V12,
            VPACK_SECTION_COUNT_V12,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            false,
            false,
        ),
        VPCK_VERSION_V13 => (
            VPACK_HEADER_BYTES_V13,
            VPACK_SECTION_COUNT_V13,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            false,
        ),
        VPCK_VERSION_V14 => (
            VPACK_HEADER_BYTES_V14,
            VPACK_SECTION_COUNT_V14,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            false,
        ),
        VPCK_VERSION_V15 => (
            VPACK_HEADER_BYTES_V15,
            VPACK_SECTION_COUNT_V15,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
        ),
        VPCK_VERSION_V16 => (
            VPACK_HEADER_BYTES_V16,
            VPACK_SECTION_COUNT_V16,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
        ),
        VPCK_VERSION_V17 => (
            VPACK_HEADER_BYTES_V17,
            VPACK_SECTION_COUNT_V17,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
        ),
        VPCK_VERSION_V18 => (
            VPACK_HEADER_BYTES_V18,
            VPACK_SECTION_COUNT_V18,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
        ),
        _ => (
            VPACK_HEADER_BYTES,
            VPACK_SECTION_COUNT,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
        ),
    };

    if raw_bytes.len() < header_bytes {
        return Err(VpackError::TruncatedHeader {
            expected: header_bytes,
        });
    }

    let mut cursor = ByteCursor::new(&raw_bytes[..header_bytes]);
    let magic = cursor.read_array::<4>()?;
    let version = cursor.read_u32()?;
    let flags = cursor.read_u32()?;
    let payload_crc32 = cursor.read_u32()?;
    let total_size = cursor.read_u64()?;
    let mod_count = cursor.read_u32()?;
    let block_count = cursor.read_u32()?;
    let template_count = cursor.read_u32()?;
    let heavy_template_count = cursor.read_u32()?;
    let meshlet_count = cursor.read_u32()?;
    let vertex_count = cursor.read_u32()?;
    let triangle_count = cursor.read_u32()?;
    let uv_count = cursor.read_u32()?;
    let sparse_bitmask_word_count = cursor.read_u32()?;
    let sparse_palette_count = cursor.read_u32()?;
    let sparse_color_count = cursor.read_u32()?;
    let emitter_count = cursor.read_u32()?;
    let biome_count = cursor.read_u32()?;
    let biome_layer_count = cursor.read_u32()?;
    let structure_count = cursor.read_u32()?;
    let structure_voxel_count = cursor.read_u32()?;
    let structure_palette_count = cursor.read_u32()?;
    let structure_param_count = cursor.read_u32()?;
    let biome_structure_count = cursor.read_u32()?;
    let wasm_module_count = if has_wasm_field {
        cursor.read_u32()?
    } else {
        0
    };
    let worldgen_module_count = if has_worldgen_field {
        cursor.read_u32()?
    } else {
        0
    };
    let worldgen_graph_count = if has_worldgen_graph_field {
        cursor.read_u32()?
    } else {
        0
    };
    let ecs_wasm_module_count = if has_ecs_wasm_field {
        cursor.read_u32()?
    } else {
        0
    };
    let (block_tag_count, mob_species_count, mob_rig_count, blockbench_model_count) =
        if has_mob_fields {
            (
                cursor.read_u32()?,
                cursor.read_u32()?,
                cursor.read_u32()?,
                cursor.read_u32()?,
            )
        } else {
            (0, 0, 0, 0)
        };
    let entity_prefab_count = if has_entity_prefabs_field {
        cursor.read_u32()?
    } else {
        0
    };
    let (mob_tag_count, structure_tag_count, block_rule_count, world_ticker_count) =
        if has_v10_fields {
            (
                cursor.read_u32()?,
                cursor.read_u32()?,
                cursor.read_u32()?,
                cursor.read_u32()?,
            )
        } else {
            (0, 0, 0, 0)
        };
    let fluid_count = if has_v11_fields {
        cursor.read_u32()?
    } else {
        0
    };
    let wfc_rules_count = if has_v12_fields {
        cursor.read_u32()?
    } else {
        0
    };
    let vegetation_rule_count = if has_v13_fields {
        cursor.read_u32()?
    } else {
        0
    };
    let particle_effect_count = if has_v15_fields {
        cursor.read_u32()?
    } else {
        0
    };
    let (ui_screen_count, ui_style_count, ui_patch_count, ui_texture_count, ui_font_count) =
        if version >= VPCK_VERSION_V17 {
            (
                cursor.read_u32()?,
                cursor.read_u32()?,
                cursor.read_u32()?,
                cursor.read_u32()?,
                cursor.read_u32()?,
            )
        } else {
            (0, 0, 0, 0, 0)
        };
    let ore_rule_count = if version >= VPCK_VERSION_V18 {
        cursor.read_u32()?
    } else {
        0
    };
    let (
        sound_event_count,
        acoustic_material_count,
        sound_patch_count,
        audio_zone_count,
        sound_asset_count,
    ) = if version >= VPCK_VERSION {
        (
            cursor.read_u32()?,
            cursor.read_u32()?,
            cursor.read_u32()?,
            cursor.read_u32()?,
            cursor.read_u32()?,
        )
    } else {
        (0, 0, 0, 0, 0)
    };
    let texture_width = cursor.read_u32()?;
    let texture_height = cursor.read_u32()?;
    let texture_layers = cursor.read_u32()?;
    let texture_mip_levels = cursor.read_u32()?;
    let texture_total_bytes = cursor.read_u64()?;

    let mut texture_mip_levels_info = [TextureMipLevelInfo::default(); TEXTURE_MIP_LEVELS_CAP];
    for level_info in &mut texture_mip_levels_info {
        *level_info = TextureMipLevelInfo {
            width: cursor.read_u32()?,
            height: cursor.read_u32()?,
            offset: cursor.read_u64()?,
            size: cursor.read_u64()?,
        };
    }

    let mut sections = [VpackSection::default(); VPACK_SECTION_COUNT];
    for section in sections.iter_mut().take(section_count) {
        *section = VpackSection {
            offset: cursor.read_u64()?,
            size: cursor.read_u64()?,
        };
    }

    debug_assert_eq!(cursor.offset, header_bytes);

    Ok(VpackHeader {
        magic,
        version,
        flags,
        payload_crc32,
        total_size,
        mod_count,
        block_count,
        template_count,
        heavy_template_count,
        meshlet_count,
        vertex_count,
        triangle_count,
        uv_count,
        sparse_bitmask_word_count,
        sparse_palette_count,
        sparse_color_count,
        emitter_count,
        biome_count,
        biome_layer_count,
        structure_count,
        structure_voxel_count,
        structure_palette_count,
        structure_param_count,
        biome_structure_count,
        wasm_module_count,
        worldgen_module_count,
        worldgen_graph_count,
        ecs_wasm_module_count,
        block_tag_count,
        mob_species_count,
        mob_rig_count,
        blockbench_model_count,
        entity_prefab_count,
        mob_tag_count,
        structure_tag_count,
        block_rule_count,
        world_ticker_count,
        fluid_count,
        wfc_rules_count,
        vegetation_rule_count,
        particle_effect_count,
        ui_screen_count,
        ui_style_count,
        ui_patch_count,
        ui_texture_count,
        ui_font_count,
        ore_rule_count,
        sound_event_count,
        acoustic_material_count,
        sound_patch_count,
        audio_zone_count,
        sound_asset_count,
        texture_width,
        texture_height,
        texture_layers,
        texture_mip_levels,
        texture_total_bytes,
        texture_mip_levels_info,
        sections,
    })
}

fn validate_vpack_header_and_crc(raw_bytes: &[u8]) -> Result<(VpackHeader, u64, u64), VpackError> {
    let header = decode_vpack_header(raw_bytes)?;

    if header.magic != VPCK_MAGIC {
        return Err(VpackError::InvalidMagic {
            found: header.magic,
        });
    }
    if !(VPCK_VERSION_V2..=VPCK_VERSION).contains(&header.version) {
        return Err(VpackError::UnsupportedVersion {
            found: header.version,
            expected: VPCK_VERSION,
        });
    }
    let header_bytes = match header.version {
        VPCK_VERSION_V2 => VPACK_HEADER_BYTES_V2,
        VPCK_VERSION_V3 => VPACK_HEADER_BYTES_V3,
        VPCK_VERSION_V4 => VPACK_HEADER_BYTES_V4,
        VPCK_VERSION_V5 => VPACK_HEADER_BYTES_V5,
        VPCK_VERSION_V6 => VPACK_HEADER_BYTES_V6,
        VPCK_VERSION_V7 => VPACK_HEADER_BYTES_V7,
        VPCK_VERSION_V8 => VPACK_HEADER_BYTES_V8,
        VPCK_VERSION_V9 => VPACK_HEADER_BYTES_V9,
        VPCK_VERSION_V10 => VPACK_HEADER_BYTES_V10,
        VPCK_VERSION_V11 => VPACK_HEADER_BYTES_V11,
        VPCK_VERSION_V12 => VPACK_HEADER_BYTES_V12,
        VPCK_VERSION_V13 => VPACK_HEADER_BYTES_V13,
        VPCK_VERSION_V14 => VPACK_HEADER_BYTES_V14,
        VPCK_VERSION_V15 => VPACK_HEADER_BYTES_V15,
        VPCK_VERSION_V16 => VPACK_HEADER_BYTES_V16,
        VPCK_VERSION_V17 => VPACK_HEADER_BYTES_V17,
        VPCK_VERSION_V18 => VPACK_HEADER_BYTES_V18,
        _ => VPACK_HEADER_BYTES,
    };
    let biome_globals_bytes: u64 = if header.version < VPCK_VERSION_V5 {
        48
    } else {
        size_of::<BiomeGlobals>() as u64
    };
    let biome_record_bytes: u64 = if header.version < VPCK_VERSION_V4 {
        48
    } else if header.version < VPCK_VERSION_V5 {
        64
    } else {
        size_of::<BiomeDefinition>() as u64
    };
    if header.total_size != raw_bytes.len() as u64 {
        return Err(VpackError::SizeMismatch {
            actual: raw_bytes.len(),
            declared: header.total_size,
        });
    }

    let computed_crc = crc32fast::hash(&raw_bytes[header_bytes..]);
    if computed_crc != header.payload_crc32 {
        return Err(VpackError::CrcMismatch {
            computed: computed_crc,
            expected: header.payload_crc32,
        });
    }

    if header.block_count == 0 || (header.block_count as usize) > MAX_BLOCK_ID + 1 {
        return Err(VpackError::InvalidBlockCount {
            count: header.block_count,
        });
    }
    if (header.texture_mip_levels as usize) > TEXTURE_MIP_LEVELS_CAP {
        return Err(VpackError::InvalidMipLevels {
            levels: header.texture_mip_levels,
        });
    }

    Ok((header, biome_globals_bytes, biome_record_bytes))
}

fn validate_vpack_section_sizes(
    header: &VpackHeader,
    biome_globals_bytes: u64,
    biome_record_bytes: u64,
) -> Result<(), VpackError> {
    for (section_index, section_info) in header.sections.iter().enumerate() {
        if !range_within_bounds(section_info.offset, section_info.size, header.total_size) {
            return Err(VpackError::SectionOutOfBounds { section_index });
        }
    }

    if !validate_section_size(
        header,
        VpackSectionId::BlockRegistry,
        header.block_count as u64 * size_of::<BlockDefinition>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::BlockPhysics,
        header.block_count as u64 * size_of::<PhysicsDefinition>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::MeshTemplates,
        header.template_count as u64 * size_of::<MeshTemplate>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::HeavyTemplates,
        header.heavy_template_count as u64 * size_of::<HeavyTemplate>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::TemplateMeshlets,
        header.meshlet_count as u64 * size_of::<TemplateMeshlet>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::TemplateVertices,
        header.vertex_count as u64 * size_of::<[f32; 4]>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::TemplateColors,
        header.vertex_count as u64 * size_of::<u32>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::TemplateTriangles,
        header.triangle_count as u64 * size_of::<u32>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::TemplateUvs,
        header.uv_count as u64 * size_of::<[f32; 2]>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::SparseDescriptors,
        header.template_count as u64 * size_of::<SparseTemplateDescriptor>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::SparseBitmasks,
        header.sparse_bitmask_word_count as u64 * size_of::<u32>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::SparsePalettes,
        header.sparse_palette_count as u64 * size_of::<u32>() as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::SparseColors,
        header.sparse_color_count as u64,
    ) || !validate_section_size(
        header,
        VpackSectionId::LightEmitters,
        header.emitter_count as u64 * size_of::<LightEmitterDefinition>() as u64,
    ) || !validate_section_size(header, VpackSectionId::BiomeGlobals, biome_globals_bytes)
        || !validate_section_size(
            header,
            VpackSectionId::BiomeDefinitions,
            header.biome_count as u64 * biome_record_bytes,
        )
        || !validate_section_size(
            header,
            VpackSectionId::BiomeNoiseLayers,
            header.biome_layer_count as u64 * size_of::<BiomeNoiseLayer>() as u64,
        )
        || !validate_section_size(
            header,
            VpackSectionId::TextureMipsRgba8,
            header.texture_total_bytes,
        )
        || !validate_section_size(
            header,
            VpackSectionId::StructureDefinitions,
            header.structure_count as u64 * size_of::<StructureDefinition>() as u64,
        )
        || !validate_section_size(
            header,
            VpackSectionId::StructureVoxels,
            header.structure_voxel_count as u64 * size_of::<u32>() as u64,
        )
        || !validate_section_size(
            header,
            VpackSectionId::StructurePaletteEntries,
            header.structure_palette_count as u64 * size_of::<StructurePaletteEntry>() as u64,
        )
        || !validate_section_size(
            header,
            VpackSectionId::StructureParams,
            header.structure_param_count as u64 * size_of::<StructureParam>() as u64,
        )
        || !validate_section_size(
            header,
            VpackSectionId::BiomeStructures,
            header.biome_structure_count as u64 * size_of::<BiomeStructureEntry>() as u64,
        )
        || (header.version >= VPCK_VERSION_V6
            && !validate_section_size(
                header,
                VpackSectionId::BlockBehaviors,
                header.block_count as u64 * size_of::<BlockBehaviorDefinition>() as u64,
            ))
    {
        return Err(VpackError::SectionSizeMismatch);
    }

    Ok(())
}

pub fn decode_vpack(raw_bytes: &[u8]) -> Result<VpackData, VpackError> {
    let (header, biome_globals_bytes, biome_record_bytes) = validate_vpack_header_and_crc(raw_bytes)?;
    validate_vpack_section_sizes(&header, biome_globals_bytes, biome_record_bytes)?;

    let mods = decode_mod_manifests(
        section_bytes(raw_bytes, &header, VpackSectionId::ModManifests),
        header.mod_count as usize,
    )?;
    let block_names = decode_string_table(
        section_bytes(raw_bytes, &header, VpackSectionId::BlockNames),
        header.block_count as usize,
    )?;
    let structure_names = decode_string_table(
        section_bytes(raw_bytes, &header, VpackSectionId::StructureNames),
        header.structure_count as usize,
    )?;
    let structure_handlers = decode_string_table(
        section_bytes(raw_bytes, &header, VpackSectionId::StructureHandlers),
        header.structure_count as usize,
    )?;
    let wasm_modules = if header.version == VPCK_VERSION_V2 {
        Vec::new()
    } else {
        decode_wasm_modules_section(
            section_bytes(raw_bytes, &header, VpackSectionId::WasmModules),
            header.wasm_module_count as usize,
        )?
    };
    let (worldgen_modules, worldgen_config, biome_generators, biome_custom_params) =
        if header.version < VPCK_VERSION_V4 {
            (
                Vec::new(),
                VpackWorldgenConfig::default(),
                vec![String::new(); header.biome_count as usize],
                Vec::new(),
            )
        } else {
            let wg_modules = decode_string_pairs(
                section_bytes(raw_bytes, &header, VpackSectionId::WorldgenModules),
                header.worldgen_module_count as usize,
            )?
            .into_iter()
            .map(|(module_name, slang_source)| VpackWorldgenModule {
                module_name,
                slang_source,
            })
            .collect();
            let mut wg_cfg_iter = decode_string_table(
                section_bytes(raw_bytes, &header, VpackSectionId::WorldgenConfig),
                2,
            )?
            .into_iter();
            let wg_cfg = VpackWorldgenConfig {
                pipeline_name: wg_cfg_iter.next().unwrap_or_default(),
                default_biome_generator: wg_cfg_iter.next().unwrap_or_default(),
            };
            let generators = decode_string_table(
                section_bytes(raw_bytes, &header, VpackSectionId::BiomeGenerators),
                header.biome_count as usize,
            )?;
            let custom_params =
                section_bytes(raw_bytes, &header, VpackSectionId::BiomeCustomParams).to_vec();
            (wg_modules, wg_cfg, generators, custom_params)
        };
    let worldgen_graphs = if header.version < VPCK_VERSION_V5 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::WorldgenGraphs),
            header.worldgen_graph_count as usize,
        )?
        .into_iter()
        .map(|(graph_name, json_source)| VpackWorldgenGraph {
            graph_name,
            json_source,
        })
        .collect()
    };
    let block_behaviors = if header.version < VPCK_VERSION_V6 {
        vec![BlockBehaviorDefinition::default(); header.block_count as usize]
    } else {
        clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::BlockBehaviors),
            header.block_count as usize,
        )
    };
    let ecs_wasm_modules = if header.version < VPCK_VERSION_V7 {
        Vec::new()
    } else {
        decode_ecs_wasm_modules_section(
            section_bytes(raw_bytes, &header, VpackSectionId::EcsWasmModules),
            header.ecs_wasm_module_count as usize,
        )?
    };
    let block_tags = if header.version < VPCK_VERSION_V8 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::BlockTags),
            header.block_tag_count as usize,
        )?
        .into_iter()
        .map(|(tag_name, block_name)| VpackBlockTag {
            tag_name,
            block_name,
        })
        .collect()
    };
    let mob_species = if header.version < VPCK_VERSION_V8 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::MobSpecies),
            header.mob_species_count as usize,
        )?
        .into_iter()
        .map(|(species_name, json_source)| VpackMobSpecies {
            species_name,
            json_source,
        })
        .collect()
    };
    let mob_rigs = if header.version < VPCK_VERSION_V8 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::MobRigs),
            header.mob_rig_count as usize,
        )?
        .into_iter()
        .map(|(rig_name, json_source)| VpackMobRig {
            rig_name,
            json_source,
        })
        .collect()
    };
    let blockbench_models = if header.version < VPCK_VERSION_V8 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::BlockbenchModels),
            header.blockbench_model_count as usize,
        )?
        .into_iter()
        .map(|(model_name, json_source)| VpackBlockbenchModel {
            model_name,
            json_source,
        })
        .collect()
    };
    let entity_prefabs = if header.version < VPCK_VERSION_V9 {
        Vec::new()
    } else {
        decode_entity_prefabs_section(
            section_bytes(raw_bytes, &header, VpackSectionId::EntityPrefabs),
            header.entity_prefab_count as usize,
        )?
    };
    let mob_tags = if header.version < VPCK_VERSION_V10 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::MobTags),
            header.mob_tag_count as usize,
        )?
        .into_iter()
        .map(|(tag_name, species_name)| VpackMobTag {
            tag_name,
            species_name,
        })
        .collect()
    };
    let structure_tags = if header.version < VPCK_VERSION_V10 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::StructureTags),
            header.structure_tag_count as usize,
        )?
        .into_iter()
        .map(|(tag_name, structure_name)| VpackStructureTag {
            tag_name,
            structure_name,
        })
        .collect()
    };
    let block_rules = if header.version < VPCK_VERSION_V10 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::BlockRules),
            header.block_rule_count as usize,
        )?
        .into_iter()
        .map(|(block_name, json_source)| VpackBlockRule {
            block_name,
            json_source,
        })
        .collect()
    };
    let world_tickers = if header.version < VPCK_VERSION_V10 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::WorldTickers),
            header.world_ticker_count as usize,
        )?
        .into_iter()
        .map(|(ticker_name, json_source)| VpackWorldTicker {
            ticker_name,
            json_source,
        })
        .collect()
    };
    let wfc_rules = if header.version < VPCK_VERSION_V12 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::WfcRules),
            header.wfc_rules_count as usize,
        )?
        .into_iter()
        .map(|(structure_name, json_source)| VpackWfcRules {
            structure_name,
            json_source,
        })
        .collect()
    };
    let vegetation_rules = if header.version < VPCK_VERSION_V13 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::VegetationRules),
            header.vegetation_rule_count as usize,
        )?
        .into_iter()
        .map(|(species_name, json_source)| VpackVegetationRule {
            species_name,
            json_source,
        })
        .collect()
    };
    let biome_names = if header.version < VPCK_VERSION_V14 {
        Vec::new()
    } else {
        decode_string_table(
            section_bytes(raw_bytes, &header, VpackSectionId::BiomeNames),
            header.biome_count as usize,
        )?
    };
    let biome_properties = if header.version < VPCK_VERSION_V15 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::BiomeProperties),
            header.biome_count as usize,
        )?
        .into_iter()
        .map(|(name, json_source)| VpackBiomeProperties { name, json_source })
        .collect()
    };
    let particle_effects = if header.version < VPCK_VERSION_V15 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::ParticleEffects),
            header.particle_effect_count as usize,
        )?
        .into_iter()
        .map(|(name, json_source)| VpackParticleEffect { name, json_source })
        .collect()
    };
    let structure_properties = if header.version < VPCK_VERSION_V16 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::StructureProperties),
            header.structure_count as usize,
        )?
        .into_iter()
        .map(|(name, json_source)| VpackStructureProperties { name, json_source })
        .collect()
    };
    let ui_screens = if header.version < VPCK_VERSION_V17 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::UiScreens),
            header.ui_screen_count as usize,
        )?
        .into_iter()
        .map(|(name, json_source)| VpackUiScreen { name, json_source })
        .collect()
    };
    let ui_styles = if header.version < VPCK_VERSION_V17 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::UiStyles),
            header.ui_style_count as usize,
        )?
        .into_iter()
        .map(|(name, json_source)| VpackUiStyle { name, json_source })
        .collect()
    };
    let ui_patches = if header.version < VPCK_VERSION_V17 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::UiPatches),
            header.ui_patch_count as usize,
        )?
        .into_iter()
        .map(|(name, json_source)| VpackUiPatch { name, json_source })
        .collect()
    };
    let ui_textures = if header.version < VPCK_VERSION_V17 {
        Vec::new()
    } else {
        decode_binary_entries(
            section_bytes(raw_bytes, &header, VpackSectionId::UiTextures),
            header.ui_texture_count as usize,
        )?
        .into_iter()
        .map(|(name, png_bytes)| VpackUiTexture { name, png_bytes })
        .collect()
    };
    let ui_fonts = if header.version < VPCK_VERSION_V17 {
        Vec::new()
    } else {
        decode_binary_entries(
            section_bytes(raw_bytes, &header, VpackSectionId::UiFonts),
            header.ui_font_count as usize,
        )?
        .into_iter()
        .map(|(name, font_bytes)| VpackUiFont { name, font_bytes })
        .collect()
    };
    let cave_config_json = if header.version < VPCK_VERSION_V18 {
        String::new()
    } else {
        String::from_utf8(section_bytes(raw_bytes, &header, VpackSectionId::CaveConfig).to_vec())
            .map_err(|_| VpackError::InvalidUtf8)?
    };
    let underground_biomes_json = if header.version < VPCK_VERSION_V18 {
        String::new()
    } else {
        String::from_utf8(
            section_bytes(raw_bytes, &header, VpackSectionId::UndergroundBiomes).to_vec(),
        )
        .map_err(|_| VpackError::InvalidUtf8)?
    };
    let ore_rules = if header.version < VPCK_VERSION_V18 {
        Vec::new()
    } else {
        decode_string_pairs(
            section_bytes(raw_bytes, &header, VpackSectionId::OreRules),
            header.ore_rule_count as usize,
        )?
        .into_iter()
        .map(|(ore_name, json_source)| VpackOreRule {
            ore_name,
            json_source,
        })
        .collect()
    };
    let audio = if header.version < VPCK_VERSION {
        VpackAudio::default()
    } else {
        VpackAudio {
            events: decode_string_pairs(
                section_bytes(raw_bytes, &header, VpackSectionId::SoundEvents),
                header.sound_event_count as usize,
            )?,
            materials: decode_string_pairs(
                section_bytes(raw_bytes, &header, VpackSectionId::AcousticMaterials),
                header.acoustic_material_count as usize,
            )?,
            patches: decode_string_pairs(
                section_bytes(raw_bytes, &header, VpackSectionId::SoundPatches),
                header.sound_patch_count as usize,
            )?,
            zones: decode_string_pairs(
                section_bytes(raw_bytes, &header, VpackSectionId::AudioZones),
                header.audio_zone_count as usize,
            )?,
            assets: decode_binary_entries(
                section_bytes(raw_bytes, &header, VpackSectionId::SoundAssets),
                header.sound_asset_count as usize,
            )?,
        }
    };
    let (fluid_names, fluid_definitions) = if header.version < VPCK_VERSION_V11 {
        (Vec::new(), Vec::new())
    } else {
        let names = decode_string_table(
            section_bytes(raw_bytes, &header, VpackSectionId::FluidNames),
            header.fluid_count as usize,
        )?;
        let definitions = clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::FluidDefinitions),
            header.fluid_count as usize,
        );
        (names, definitions)
    };
    let biome_definitions = if header.version < VPCK_VERSION_V4 {
        decode_legacy_biome_definitions_48(
            section_bytes(raw_bytes, &header, VpackSectionId::BiomeDefinitions),
            header.biome_count as usize,
        )
    } else if header.version < VPCK_VERSION_V5 {
        decode_legacy_biome_definitions_64(
            section_bytes(raw_bytes, &header, VpackSectionId::BiomeDefinitions),
            header.biome_count as usize,
        )
    } else {
        clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::BiomeDefinitions),
            header.biome_count as usize,
        )
    };

    let biome_globals = if header.version < VPCK_VERSION_V5 {
        decode_legacy_biome_globals_48(section_bytes(
            raw_bytes,
            &header,
            VpackSectionId::BiomeGlobals,
        ))
    } else if header.version < VPCK_VERSION_V11 {
        decode_legacy_biome_globals_96(section_bytes(
            raw_bytes,
            &header,
            VpackSectionId::BiomeGlobals,
        ))
    } else {
        bytemuck::pod_read_unaligned(section_bytes(
            raw_bytes,
            &header,
            VpackSectionId::BiomeGlobals,
        ))
    };

    let mip0_bytes = (header.texture_width as u64)
        * (header.texture_height as u64)
        * (header.texture_layers as u64)
        * 4;

    Ok(VpackData {
        mods,
        block_names,
        block_registry: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::BlockRegistry),
            header.block_count as usize,
        ),
        block_physics: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::BlockPhysics),
            header.block_count as usize,
        ),
        block_behaviors,
        block_tags,
        mob_species,
        mob_rigs,
        blockbench_models,
        mesh_templates: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::MeshTemplates),
            header.template_count as usize,
        ),
        heavy_templates: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::HeavyTemplates),
            header.heavy_template_count as usize,
        ),
        template_meshlets: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::TemplateMeshlets),
            header.meshlet_count as usize,
        ),
        template_vertices: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::TemplateVertices),
            header.vertex_count as usize,
        ),
        template_colors: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::TemplateColors),
            header.vertex_count as usize,
        ),
        template_triangles: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::TemplateTriangles),
            header.triangle_count as usize,
        ),
        template_uvs: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::TemplateUvs),
            header.uv_count as usize,
        ),
        sparse_descriptors: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::SparseDescriptors),
            header.template_count as usize,
        ),
        sparse_bitmasks: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::SparseBitmasks),
            header.sparse_bitmask_word_count as usize,
        ),
        sparse_palettes: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::SparsePalettes),
            header.sparse_palette_count as usize,
        ),
        sparse_colors: section_bytes(raw_bytes, &header, VpackSectionId::SparseColors).to_vec(),
        emitter_definitions: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::LightEmitters),
            header.emitter_count as usize,
        ),
        biome_globals,
        biome_definitions,
        biome_noise_layers: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::BiomeNoiseLayers),
            header.biome_layer_count as usize,
        ),
        texture_mip_chain: TextureMipChain {
            pixels: section_bytes(raw_bytes, &header, VpackSectionId::TextureMipsRgba8).to_vec(),
            levels: header.texture_mip_levels_info,
            level_count: header.texture_mip_levels,
            width: header.texture_width,
            height: header.texture_height,
            layers: header.texture_layers,
            total_bytes: header.texture_total_bytes,
            mip0_bytes,
        },
        structure_definitions: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::StructureDefinitions),
            header.structure_count as usize,
        ),
        structure_names,
        structure_handlers,
        structure_voxels: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::StructureVoxels),
            header.structure_voxel_count as usize,
        ),
        structure_palette_entries: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::StructurePaletteEntries),
            header.structure_palette_count as usize,
        ),
        structure_params: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::StructureParams),
            header.structure_param_count as usize,
        ),
        biome_structures: clone_typed_section(
            section_bytes(raw_bytes, &header, VpackSectionId::BiomeStructures),
            header.biome_structure_count as usize,
        ),
        wasm_modules,
        worldgen_modules,
        worldgen_config,
        biome_generators,
        biome_names,
        biome_custom_params,
        worldgen_graphs,
        ecs_wasm_modules,
        entity_prefabs,
        mob_tags,
        structure_tags,
        block_rules,
        world_tickers,
        wfc_rules,
        vegetation_rules,
        biome_properties,
        particle_effects,
        structure_properties,
        ui_screens,
        ui_styles,
        ui_patches,
        ui_textures,
        ui_fonts,
        cave_config_json,
        underground_biomes_json,
        ore_rules,
        audio,
        fluid_names,
        fluid_definitions,
    })
}

fn decode_binary_entries(
    raw_bytes: &[u8],
    count: usize,
) -> Result<Vec<(String, Vec<u8>)>, VpackError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut entries = Vec::with_capacity(count);
    let mut offset = 0usize;
    for _ in 0..count {
        let name_len = read_u32_le_at(raw_bytes, offset)
            .ok_or(VpackError::MalformedStringTable)? as usize;
        offset += 4;
        if offset + name_len + 4 > raw_bytes.len() {
            return Err(VpackError::MalformedStringTable);
        }
        let name = String::from_utf8(raw_bytes[offset..offset + name_len].to_vec())
            .map_err(|_| VpackError::InvalidUtf8)?;
        offset += name_len;
        let data_len = read_u32_le_at(raw_bytes, offset)
            .ok_or(VpackError::MalformedStringTable)? as usize;
        offset += 4;
        if offset + data_len > raw_bytes.len() {
            return Err(VpackError::MalformedStringTable);
        }
        let data = raw_bytes[offset..offset + data_len].to_vec();
        offset += data_len;
        entries.push((name, data));
    }
    Ok(entries)
}

fn decode_entity_prefabs_section(
    raw_bytes: &[u8],
    count: usize,
) -> Result<Vec<VpackEntityPrefab>, VpackError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut prefabs = Vec::with_capacity(count);
    let mut offset = 0usize;
    for _ in 0..count {
        if offset + 12 > raw_bytes.len() {
            return Err(VpackError::MalformedEntityPrefabTable);
        }
        let target_kind = raw_bytes[offset];
        let target_id = read_u32_le_at(raw_bytes, offset + 4)
            .ok_or(VpackError::MalformedEntityPrefabTable)?;
        let name_len = read_u32_le_at(raw_bytes, offset + 8)
            .ok_or(VpackError::MalformedEntityPrefabTable)? as usize;
        offset += 12;
        if offset + name_len + 4 > raw_bytes.len() {
            return Err(VpackError::MalformedEntityPrefabTable);
        }
        let component_name = std::str::from_utf8(&raw_bytes[offset..offset + name_len])
            .map_err(|_| VpackError::InvalidUtf8)?
            .to_owned();
        offset += name_len;
        let data_len = read_u32_le_at(raw_bytes, offset)
            .ok_or(VpackError::MalformedEntityPrefabTable)? as usize;
        offset += 4;
        if offset + data_len > raw_bytes.len() {
            return Err(VpackError::MalformedEntityPrefabTable);
        }
        let raw_data = raw_bytes[offset..offset + data_len].to_vec();
        offset += data_len;
        prefabs.push(VpackEntityPrefab {
            target_kind,
            target_id,
            component_name,
            raw_bytes: raw_data,
        });
    }
    Ok(prefabs)
}

fn decode_legacy_biome_globals_96(raw_bytes: &[u8]) -> BiomeGlobals {
    if raw_bytes.len() < 96 {
        return BiomeGlobals::default();
    }
    let mut padded = [0u8; core::mem::size_of::<BiomeGlobals>()];
    padded[..96].copy_from_slice(&raw_bytes[..96]);
    bytemuck::pod_read_unaligned(&padded)
}

fn decode_legacy_biome_globals_48(raw_bytes: &[u8]) -> BiomeGlobals {
    let mut globals = BiomeGlobals::default();
    let (
        Some(offset_x),
        Some(offset_y),
        Some(semente),
        Some(num_biomas),
        Some(num_camadas_total),
        Some(forca_distorcao),
        Some(limiar_transicao),
        Some(frequencia_temperatura),
        Some(frequencia_umidade),
    ) = (
        read_f32_le_at(raw_bytes, 0),
        read_f32_le_at(raw_bytes, 4),
        read_u32_le_at(raw_bytes, 8),
        read_u32_le_at(raw_bytes, 12),
        read_u32_le_at(raw_bytes, 16),
        read_f32_le_at(raw_bytes, 20),
        read_f32_le_at(raw_bytes, 24),
        read_f32_le_at(raw_bytes, 28),
        read_f32_le_at(raw_bytes, 32),
    )
    else {
        return globals;
    };
    globals.offset_mundial = [offset_x, offset_y];
    globals.semente = semente;
    globals.num_biomas = num_biomas;
    globals.num_camadas_total = num_camadas_total;
    globals.forca_distorcao = forca_distorcao;
    globals.limiar_transicao = limiar_transicao;
    globals.frequencia_temperatura = frequencia_temperatura;
    globals.frequencia_umidade = frequencia_umidade;
    globals
}

fn decode_legacy_biome_definitions_48(raw_bytes: &[u8], count: usize) -> Vec<BiomeDefinition> {
    let mut output = Vec::with_capacity(count);
    for chunk in raw_bytes.as_chunks::<48>().0.iter().take(count) {
        let mut padded = [0u8; 80];
        padded[..48].copy_from_slice(chunk);
        output.push(bytemuck::pod_read_unaligned(&padded));
    }
    output
}

fn decode_legacy_biome_definitions_64(raw_bytes: &[u8], count: usize) -> Vec<BiomeDefinition> {
    let mut output = Vec::with_capacity(count);
    for chunk in raw_bytes.as_chunks::<64>().0.iter().take(count) {
        let mut padded = [0u8; 80];
        padded[..64].copy_from_slice(chunk);
        output.push(bytemuck::pod_read_unaligned(&padded));
    }
    output
}

pub fn structure_key_equals(buffer: &[u8; STRUCTURE_KEY_CAPACITY], length: u32, key: &str) -> bool {
    let key_length = length as usize;
    if key_length != key.len() || key_length > STRUCTURE_KEY_CAPACITY {
        return false;
    }
    &buffer[..key_length] == key.as_bytes()
}

pub fn structure_palette_lookup(entries: &[StructurePaletteEntry], key: &str) -> Option<u32> {
    for entry in entries {
        if structure_key_equals(&entry.key, entry.key_length, key) {
            return Some(entry.block_id);
        }
    }
    None
}

pub fn structure_param_lookup(params: &[StructureParam], key: &str, default_value: f32) -> f32 {
    for param in params {
        if structure_key_equals(&param.key, param.key_length, key) {
            return param.value;
        }
    }
    default_value
}

pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash_value = TEXTURE_MIP_FNV1A_OFFSET_BASIS;
    for &byte_value in bytes {
        hash_value ^= byte_value as u64;
        hash_value = hash_value.wrapping_mul(TEXTURE_MIP_FNV1A_PRIME);
    }
    hash_value
}

fn range_within_bounds(offset: u64, size: u64, total_size: u64) -> bool {
    offset
        .checked_add(size)
        .is_some_and(|end| end <= total_size)
}

fn validate_section_size(
    header: &VpackHeader,
    section_id: VpackSectionId,
    expected_bytes: u64,
) -> bool {
    header.sections[section_id as usize].size == expected_bytes
}

fn section_bytes<'a>(
    raw_bytes: &'a [u8],
    header: &VpackHeader,
    section_id: VpackSectionId,
) -> &'a [u8] {
    let section_info = header.sections[section_id as usize];
    let start = section_info.offset as usize;
    let end = start + section_info.size as usize;
    &raw_bytes[start..end]
}

fn clone_typed_section<T: Pod>(raw_bytes: &[u8], count: usize) -> Vec<T> {
    if count == 0 {
        return Vec::new();
    }
    let item_size = size_of::<T>();
    let mut output = Vec::with_capacity(count);
    for index in 0..count {
        let start = index * item_size;
        let end = start + item_size;
        output.push(bytemuck::pod_read_unaligned(&raw_bytes[start..end]));
    }
    output
}

fn read_u32_le_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let array: [u8; 4] = bytes.get(offset..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(array))
}

fn read_f32_le_at(bytes: &[u8], offset: usize) -> Option<f32> {
    let end = offset.checked_add(4)?;
    let array: [u8; 4] = bytes.get(offset..end)?.try_into().ok()?;
    Some(f32::from_le_bytes(array))
}

fn decode_string_table(raw_bytes: &[u8], expected_count: usize) -> Result<Vec<String>, VpackError> {
    let mut output = Vec::with_capacity(expected_count);
    let mut offset = 0usize;
    for _ in 0..expected_count {
        let length_value = read_u32_le_at(raw_bytes, offset)
            .ok_or(VpackError::MalformedStringTable)? as usize;
        offset += size_of::<u32>();
        if offset + length_value > raw_bytes.len() {
            return Err(VpackError::MalformedStringTable);
        }
        let text = std::str::from_utf8(&raw_bytes[offset..offset + length_value])
            .map_err(|_| VpackError::InvalidUtf8)?;
        output.push(text.to_owned());
        offset += length_value;
    }
    Ok(output)
}

fn decode_string_pairs(
    raw_bytes: &[u8],
    pair_count: usize,
) -> Result<Vec<(String, String)>, VpackError> {
    let strings = decode_string_table(raw_bytes, pair_count * 2)?;
    let mut iter = strings.into_iter();
    let mut pairs = Vec::with_capacity(pair_count);
    while let (Some(first), Some(second)) = (iter.next(), iter.next()) {
        pairs.push((first, second));
    }
    Ok(pairs)
}

fn decode_mod_manifests(
    raw_bytes: &[u8],
    mod_count: usize,
) -> Result<Vec<VpackModInfo>, VpackError> {
    Ok(decode_string_pairs(raw_bytes, mod_count)?
        .into_iter()
        .map(|(mod_id, mod_version)| VpackModInfo {
            mod_id,
            mod_version,
        })
        .collect())
}

fn decode_wasm_modules_section(
    raw_bytes: &[u8],
    expected_count: usize,
) -> Result<Vec<VpackWasmModule>, VpackError> {
    let mut output = Vec::with_capacity(expected_count);
    let mut offset = 0usize;
    for _ in 0..expected_count {
        let name_length = read_u32_le_at(raw_bytes, offset)
            .ok_or(VpackError::MalformedWasmTable)? as usize;
        offset += size_of::<u32>();
        if offset + name_length > raw_bytes.len() {
            return Err(VpackError::MalformedWasmTable);
        }
        let handler_name = std::str::from_utf8(&raw_bytes[offset..offset + name_length])
            .map_err(|_| VpackError::InvalidUtf8)?
            .to_owned();
        offset += name_length;

        let wasm_length = read_u32_le_at(raw_bytes, offset)
            .ok_or(VpackError::MalformedWasmTable)? as usize;
        offset += size_of::<u32>();
        if offset + wasm_length > raw_bytes.len() {
            return Err(VpackError::MalformedWasmTable);
        }
        let wasm_slice = &raw_bytes[offset..offset + wasm_length];
        if !has_wasm_magic(wasm_slice) {
            return Err(VpackError::MalformedWasmTable);
        }
        output.push(VpackWasmModule {
            handler_name,
            wasm_bytes: wasm_slice.to_vec(),
        });
        offset += wasm_length;
    }
    Ok(output)
}

fn decode_ecs_wasm_modules_section(
    raw_bytes: &[u8],
    expected_count: usize,
) -> Result<Vec<VpackEcsWasmModule>, VpackError> {
    let mut output = Vec::with_capacity(expected_count);
    let mut offset = 0usize;
    for _ in 0..expected_count {
        let mod_id_length = read_u32_le_at(raw_bytes, offset)
            .ok_or(VpackError::MalformedWasmTable)? as usize;
        offset += size_of::<u32>();
        if offset + mod_id_length > raw_bytes.len() {
            return Err(VpackError::MalformedWasmTable);
        }
        let mod_id = std::str::from_utf8(&raw_bytes[offset..offset + mod_id_length])
            .map_err(|_| VpackError::InvalidUtf8)?
            .to_owned();
        offset += mod_id_length;

        let module_name_length = read_u32_le_at(raw_bytes, offset)
            .ok_or(VpackError::MalformedWasmTable)? as usize;
        offset += size_of::<u32>();
        if offset + module_name_length > raw_bytes.len() {
            return Err(VpackError::MalformedWasmTable);
        }
        let module_name = std::str::from_utf8(&raw_bytes[offset..offset + module_name_length])
            .map_err(|_| VpackError::InvalidUtf8)?
            .to_owned();
        offset += module_name_length;

        let wasm_length = read_u32_le_at(raw_bytes, offset)
            .ok_or(VpackError::MalformedWasmTable)? as usize;
        offset += size_of::<u32>();
        if offset + wasm_length > raw_bytes.len() {
            return Err(VpackError::MalformedWasmTable);
        }
        let wasm_slice = &raw_bytes[offset..offset + wasm_length];
        if !has_wasm_magic(wasm_slice) {
            return Err(VpackError::MalformedWasmTable);
        }
        output.push(VpackEcsWasmModule {
            mod_id,
            module_name,
            wasm_bytes: wasm_slice.to_vec(),
        });
        offset += wasm_length;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn decode_real_game_vpack_and_reject_crc_corruption() {
        let pack_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        let mut raw_bytes = std::fs::read(&pack_path).expect("bin/game.vpack deve existir");
        let decoded =
            decode_vpack(&raw_bytes).expect("decode_vpack deve decodificar bin/game.vpack");

        assert_eq!(decoded.mods.len(), 1);
        assert_eq!(decoded.mods[0].mod_id, "core");
        assert!(decoded.block_registry.len() >= 17);
        assert_eq!(decoded.block_names.len(), decoded.block_registry.len());
        assert_eq!(decoded.block_names[0], "core:air");
        assert!(decoded.mesh_templates.len() >= 5);
        assert!(decoded.biome_definitions.len() >= 5);
        assert!(decoded.structure_definitions.len() >= 2);
        assert_eq!(decoded.texture_mip_chain.level_count, 5);
        assert_eq!(
            decoded.texture_mip_chain.pixels.len() as u64,
            decoded.texture_mip_chain.total_bytes
        );
        assert_eq!(decoded.worldgen_graphs.len(), 8);
        assert_eq!(decoded.biome_globals.num_graphs, 8);
        assert_ne!(
            decoded.biome_globals.terrain_graph_id,
            crate::types::NOISE_GRAPH_INVALID_ID
        );
        let compiled_graphs = decoded
            .compile_noise_graphs()
            .expect("grafos do core devem compilar sem erro");
        assert_eq!(compiled_graphs.headers.len(), 8);
        assert!(!compiled_graphs.ops.is_empty());

        let last_index = raw_bytes.len() - 1;
        raw_bytes[last_index] ^= 0x55;
        let corrupt_result = decode_vpack(&raw_bytes);
        assert!(matches!(
            corrupt_result,
            Err(VpackError::CrcMismatch { .. })
        ));
    }

    fn string_table(values: &[&str]) -> Vec<u8> {
        let mut table = Vec::new();
        for value in values {
            table.extend_from_slice(&(value.len() as u32).to_le_bytes());
            table.extend_from_slice(value.as_bytes());
        }
        table
    }

    fn minimal_pack(version: u32, header_bytes: usize, section_count: usize) -> Vec<u8> {
        let count_fields = match version {
            VPCK_VERSION => 47,
            VPCK_VERSION_V18 => 42,
            VPCK_VERSION_V17 => 41,
            VPCK_VERSION_V15 | VPCK_VERSION_V16 => 36,
            VPCK_VERSION_V13 | VPCK_VERSION_V14 => 35,
            _ => 34,
        };
        let mut payloads = vec![Vec::new(); section_count];
        payloads[VpackSectionId::BlockNames as usize] = string_table(&["core:air"]);
        payloads[VpackSectionId::BlockRegistry as usize] = vec![0; size_of::<BlockDefinition>()];
        payloads[VpackSectionId::BlockPhysics as usize] = vec![0; size_of::<PhysicsDefinition>()];
        payloads[VpackSectionId::BlockBehaviors as usize] =
            vec![0; size_of::<BlockBehaviorDefinition>()];
        payloads[VpackSectionId::BiomeGlobals as usize] = vec![0; size_of::<BiomeGlobals>()];
        payloads[VpackSectionId::WorldgenConfig as usize] = string_table(&["", ""]);
        payloads[VpackSectionId::WfcRules as usize] = string_table(&["core:area", "{}"]);
        if version >= VPCK_VERSION_V15 {
            payloads[VpackSectionId::BiomeProperties as usize] =
                string_table(&["core:prado", r#"{"atmosphere":{}}"#]);
            payloads[VpackSectionId::BiomeDefinitions as usize] =
                vec![0; size_of::<BiomeDefinition>()];
            payloads[VpackSectionId::BiomeGenerators as usize] = string_table(&[""]);
            payloads[VpackSectionId::ParticleEffects as usize] =
                string_table(&["core:petalas", "{}"]);
        }
        if version >= VPCK_VERSION {
            for section in [
                VpackSectionId::SoundEvents,
                VpackSectionId::AcousticMaterials,
                VpackSectionId::SoundPatches,
                VpackSectionId::AudioZones,
                VpackSectionId::SoundAssets,
            ] {
                payloads[section as usize] = string_table(&["core:som", "{}"]);
            }
        }
        if version >= VPCK_VERSION_V18 {
            payloads[VpackSectionId::CaveConfig as usize] =
                br#"{"enabled":true}"#.to_vec();
            payloads[VpackSectionId::UndergroundBiomes as usize] =
                br#"{"biomes":[]}"#.to_vec();
            payloads[VpackSectionId::OreRules as usize] =
                string_table(&["core:iron", r#"{"name":"core:iron"}"#]);
        }
        if version >= VPCK_VERSION_V13 {
            payloads[VpackSectionId::VegetationRules as usize] =
                string_table(&["core:rose", r#"{"name":"core:rose"}"#]);
        }
        if version >= VPCK_VERSION_V14 {
            payloads[VpackSectionId::BiomeDefinitions as usize] =
                vec![0; size_of::<BiomeDefinition>()];
            payloads[VpackSectionId::BiomeGenerators as usize] = string_table(&[""]);
            payloads[VpackSectionId::BiomeNames as usize] = string_table(&["core:planicies"]);
        }

        let mut counts = vec![0u32; count_fields];
        counts[1] = 1;
        counts[33] = 1;
        if version >= VPCK_VERSION_V13 {
            counts[34] = 1;
        }
        if version >= VPCK_VERSION_V14 {
            counts[12] = 1;
        }
        if version >= VPCK_VERSION_V15 {
            counts[35] = 1;
        }
        if version >= VPCK_VERSION_V18 {
            counts[41] = 1;
        }
        if version >= VPCK_VERSION {
            counts[42..47].fill(1);
        }

        let mut body = Vec::new();
        let mut sections = Vec::new();
        for payload in &payloads {
            sections.push(((header_bytes + body.len()) as u64, payload.len() as u64));
            body.extend_from_slice(payload);
        }

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&VPCK_MAGIC);
        bytes.extend_from_slice(&version.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&crc32fast::hash(&body).to_le_bytes());
        bytes.extend_from_slice(&((header_bytes + body.len()) as u64).to_le_bytes());
        for count in counts {
            bytes.extend_from_slice(&count.to_le_bytes());
        }
        bytes.resize(bytes.len() + 4 * 4 + 8 + TEXTURE_MIP_LEVELS_CAP * 24, 0);
        for (offset, size) in sections {
            bytes.extend_from_slice(&offset.to_le_bytes());
            bytes.extend_from_slice(&size.to_le_bytes());
        }
        assert_eq!(bytes.len(), header_bytes);
        bytes.extend_from_slice(&body);
        bytes
    }

    #[test]
    fn decode_biome_properties_and_particle_effects_from_current_version() {
        let raw_bytes = minimal_pack(VPCK_VERSION, VPACK_HEADER_BYTES, VPACK_SECTION_COUNT);
        let decoded = decode_vpack(&raw_bytes).expect("v19 deve decodificar");
        assert_eq!(decoded.biome_properties[0].name, "core:prado");
        assert_eq!(
            decoded.biome_properties[0].json_source,
            r#"{"atmosphere":{}}"#
        );
        assert_eq!(decoded.particle_effects[0].name, "core:petalas");
        assert_eq!(decoded.vegetation_rules.len(), 1);
        assert_eq!(decoded.cave_config_json, r#"{"enabled":true}"#);
        assert_eq!(decoded.underground_biomes_json, r#"{"biomes":[]}"#);
        assert_eq!(decoded.ore_rules.len(), 1);
        assert_eq!(decoded.ore_rules[0].ore_name, "core:iron");
        assert_eq!(decoded.audio.events[0].0, "core:som");
        assert_eq!(decoded.audio.assets[0].1, b"{}");
    }

    #[test]
    fn sounds_format_opens_version_18_without_audio() {
        let raw_bytes = minimal_pack(
            VPCK_VERSION_V18,
            VPACK_HEADER_BYTES_V18,
            VPACK_SECTION_COUNT_V18,
        );
        let decoded = decode_vpack(&raw_bytes).expect("v18 deve continuar abrindo");
        assert_eq!(decoded.ore_rules.len(), 1);
        assert_eq!(decoded.audio, VpackAudio::default());
    }

    #[test]
    fn sounds_format_roundtrip_keeps_sources_and_samples() {
        let raw_bytes = minimal_pack(VPCK_VERSION, VPACK_HEADER_BYTES, VPACK_SECTION_COUNT);
        let mut original = decode_vpack(&raw_bytes).expect("v19 base");
        let source = |name: &str| (name.to_owned(), r#"{"valor":1}"#.to_owned());
        original.audio = VpackAudio {
            events: vec![source("core:passo"), source("core:quebra")],
            materials: vec![source("core:pedra")],
            patches: Vec::new(),
            zones: vec![source("core:caverna")],
            assets: vec![("core:grilo".to_owned(), vec![0, 159, 255, 3])],
        };
        let encoded = encode_vpack(&original).expect("encode v19");
        let decoded = decode_vpack(&encoded).expect("decode v19");
        assert_eq!(decoded.audio, original.audio);
    }

    #[test]
    fn decode_version_16_without_underground_worldgen_sections() {
        let raw_bytes = minimal_pack(
            VPCK_VERSION_V16,
            VPACK_HEADER_BYTES_V16,
            VPACK_SECTION_COUNT_V16,
        );
        let decoded = decode_vpack(&raw_bytes).expect("v16 deve continuar abrindo");
        assert!(decoded.cave_config_json.is_empty());
        assert!(decoded.underground_biomes_json.is_empty());
        assert!(decoded.ore_rules.is_empty());
    }

    #[test]
    fn decode_version_17_without_underground_worldgen_sections() {
        let raw_bytes = minimal_pack(
            VPCK_VERSION_V17,
            VPACK_HEADER_BYTES_V17,
            VPACK_SECTION_COUNT_V17,
        );
        let decoded = decode_vpack(&raw_bytes).expect("v17 deve continuar abrindo");
        assert!(decoded.cave_config_json.is_empty());
        assert!(decoded.underground_biomes_json.is_empty());
        assert!(decoded.ore_rules.is_empty());
    }

    #[test]
    fn encode_and_decode_underground_roundtrip() {
        let raw_bytes = minimal_pack(VPCK_VERSION, VPACK_HEADER_BYTES, VPACK_SECTION_COUNT);
        let mut original = decode_vpack(&raw_bytes).expect("base");
        original.cave_config_json = r#"{"enabled":true,"world_floor":4}"#.to_owned();
        original.underground_biomes_json = r#"{"biomes":[]}"#.to_owned();
        original.ore_rules = vec![VpackOreRule {
            ore_name: "core:coal".to_owned(),
            json_source: r#"{"name":"core:coal","block":"core:air"}"#.to_owned(),
        }];
        let encoded = encode_vpack(&original).expect("encode");
        let decoded = decode_vpack(&encoded).expect("decode");
        assert_eq!(decoded.cave_config_json, original.cave_config_json);
        assert_eq!(
            decoded.underground_biomes_json,
            original.underground_biomes_json
        );
        assert_eq!(decoded.ore_rules, original.ore_rules);
    }

    #[test]
    fn decode_vegetation_rules_and_biome_names_from_version_14() {
        let raw_bytes = minimal_pack(
            VPCK_VERSION_V14,
            VPACK_HEADER_BYTES_V14,
            VPACK_SECTION_COUNT_V14,
        );
        let decoded = decode_vpack(&raw_bytes).expect("v14 deve decodificar");
        assert_eq!(
            decoded.vegetation_rules,
            vec![VpackVegetationRule {
                species_name: "core:rose".to_owned(),
                json_source: r#"{"name":"core:rose"}"#.to_owned(),
            }]
        );
        assert_eq!(decoded.biome_names, vec!["core:planicies".to_owned()]);
        assert_eq!(decoded.wfc_rules.len(), 1);
        assert!(decoded.biome_properties.is_empty());
        assert!(decoded.particle_effects.is_empty());
    }

    #[test]
    fn decode_version_13_without_biome_names() {
        let raw_bytes = minimal_pack(
            VPCK_VERSION_V13,
            VPACK_HEADER_BYTES_V13,
            VPACK_SECTION_COUNT_V13,
        );
        let decoded = decode_vpack(&raw_bytes).expect("v13 deve continuar abrindo");
        assert!(decoded.biome_names.is_empty());
        assert_eq!(decoded.vegetation_rules.len(), 1);
    }

    #[test]
    fn decode_version_12_without_vegetation_rules() {
        let raw_bytes = minimal_pack(
            VPCK_VERSION_V12,
            VPACK_HEADER_BYTES_V12,
            VPACK_SECTION_COUNT_V12,
        );
        let decoded = decode_vpack(&raw_bytes).expect("v12 deve continuar abrindo");
        assert!(decoded.vegetation_rules.is_empty());
        assert_eq!(decoded.wfc_rules[0].structure_name, "core:area");
    }

    #[test]
    fn decode_wasm_modules_section_valid_and_invalid() {
        let mut section = Vec::new();
        let name = b"meu_mod:pillar";
        let wasm = [0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00];
        section.extend_from_slice(&(name.len() as u32).to_le_bytes());
        section.extend_from_slice(name);
        section.extend_from_slice(&(wasm.len() as u32).to_le_bytes());
        section.extend_from_slice(&wasm);

        let decoded =
            decode_wasm_modules_section(&section, 1).expect("deve decodificar modulo wasm");
        assert_eq!(decoded.len(), 1);
        assert_eq!(decoded[0].handler_name, "meu_mod:pillar");
        assert_eq!(decoded[0].wasm_bytes, wasm);

        let mut bad_section = section.clone();
        bad_section[4 + name.len() + 4] = 0xFF;
        assert!(matches!(
            decode_wasm_modules_section(&bad_section, 1),
            Err(VpackError::MalformedWasmTable)
        ));
    }

    #[test]
    fn encode_vpack_round_trips_real_game_vpack_byte_exact() {
        let game_vpack_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../bin/game.vpack");
        if !game_vpack_path.is_file() {
            return;
        }
        let raw_bytes = std::fs::read(&game_vpack_path).expect("ler bin/game.vpack");
        let decoded = decode_vpack(&raw_bytes).expect("decode_vpack(bin/game.vpack)");
        let reencoded = encode_vpack(&decoded).expect("encode_vpack(decoded)");
        assert_eq!(reencoded.len(), raw_bytes.len());
        if reencoded != raw_bytes {
            let first_diff = reencoded
                .iter()
                .zip(raw_bytes.iter())
                .position(|(left, right)| left != right)
                .unwrap_or(0);
            panic!(
                "encode_vpack divergiu de bin/game.vpack no byte {first_diff} (reencoded={} original={})",
                reencoded[first_diff], raw_bytes[first_diff]
            );
        }
    }

    #[test]
    fn texture_mip_chain_generate_matches_game_vpack_byte_exact() {
        let game_vpack_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../bin/game.vpack");
        if !game_vpack_path.is_file() {
            return;
        }
        let raw_bytes = std::fs::read(&game_vpack_path).expect("ler bin/game.vpack");
        let decoded = decode_vpack(&raw_bytes).expect("decode_vpack(bin/game.vpack)");
        let chain = &decoded.texture_mip_chain;
        let mip0 = &chain.pixels[..chain.mip0_bytes as usize];
        let regenerated = crate::texture_mips::texture_mip_chain_generate(
            mip0,
            chain.width,
            chain.height,
            chain.layers,
            chain.level_count,
            chain.level_count > 1,
        );
        assert_eq!(regenerated.level_count, chain.level_count);
        assert_eq!(regenerated.total_bytes, chain.total_bytes);
        assert_eq!(regenerated.levels, chain.levels);
        assert_eq!(regenerated.pixels, chain.pixels);
    }

    #[test]
    fn truncated_sections_return_errors_without_panicking() {
        assert!(decode_binary_entries(&[1, 0], 1).is_err());
        assert!(decode_entity_prefabs_section(&[0; 8], 1).is_err());
        assert!(decode_string_table(&[5, 0, 0, 0, b'a'], 1).is_err());
        assert!(decode_wasm_modules_section(&[4, 0, 0, 0, b'a', b'b'], 1).is_err());
        assert!(decode_ecs_wasm_modules_section(&[2, 0], 1).is_err());
        let globals = decode_legacy_biome_globals_48(&[0; 12]);
        assert_eq!(globals.semente, BiomeGlobals::default().semente);
    }
}

pub fn encode_vpack(data: &VpackData) -> Result<Vec<u8>, VpackError> {
    if data.block_registry.is_empty() || data.block_registry.len() > MAX_BLOCK_ID + 1 {
        return Err(VpackError::InvalidBlockCount {
            count: data.block_registry.len() as u32,
        });
    }
    if data.block_physics.len() != data.block_registry.len()
        || data.block_names.len() != data.block_registry.len()
        || data.sparse_descriptors.len() != data.mesh_templates.len()
        || data.template_colors.len() != data.template_vertices.len()
        || data.structure_names.len() != data.structure_definitions.len()
        || data.structure_handlers.len() != data.structure_definitions.len()
        || (!data.biome_properties.is_empty()
            && data.biome_properties.len() != data.biome_definitions.len())
    {
        return Err(VpackError::SectionSizeMismatch);
    }

    let mut mod_strings = Vec::with_capacity(data.mods.len() * 2);
    for mod_info in &data.mods {
        mod_strings.push(mod_info.mod_id.as_str());
        mod_strings.push(mod_info.mod_version.as_str());
    }
    let mod_manifests_bytes = encode_string_table(&mod_strings);
    let block_name_refs: Vec<&str> = data.block_names.iter().map(String::as_str).collect();
    let block_names_bytes = encode_string_table(&block_name_refs);
    let structure_name_refs: Vec<&str> = data.structure_names.iter().map(String::as_str).collect();
    let structure_names_bytes = encode_string_table(&structure_name_refs);
    let structure_handler_refs: Vec<&str> =
        data.structure_handlers.iter().map(String::as_str).collect();
    let structure_handlers_bytes = encode_string_table(&structure_handler_refs);
    let wasm_modules_bytes = encode_wasm_modules_section(&data.wasm_modules)?;
    let ecs_wasm_modules_bytes = encode_ecs_wasm_modules_section(&data.ecs_wasm_modules)?;

    let mut worldgen_module_strings = Vec::with_capacity(data.worldgen_modules.len() * 2);
    for module in &data.worldgen_modules {
        worldgen_module_strings.push(module.module_name.as_str());
        worldgen_module_strings.push(module.slang_source.as_str());
    }
    let worldgen_modules_bytes = encode_string_table(&worldgen_module_strings);

    let mut worldgen_graph_strings = Vec::with_capacity(data.worldgen_graphs.len() * 2);
    for graph in &data.worldgen_graphs {
        worldgen_graph_strings.push(graph.graph_name.as_str());
        worldgen_graph_strings.push(graph.json_source.as_str());
    }
    let worldgen_graphs_bytes = encode_string_table(&worldgen_graph_strings);

    let worldgen_config_bytes = encode_string_table(&[
        data.worldgen_config.pipeline_name.as_str(),
        data.worldgen_config.default_biome_generator.as_str(),
    ]);

    let biome_generators_bytes =
        if data.biome_generators.is_empty() && !data.biome_definitions.is_empty() {
            let empty_refs = vec![""; data.biome_definitions.len()];
            encode_string_table(&empty_refs)
        } else {
            let refs: Vec<&str> = data.biome_generators.iter().map(String::as_str).collect();
            encode_string_table(&refs)
        };
    let biome_names_bytes = if data.biome_names.is_empty() && !data.biome_definitions.is_empty() {
        let empty_refs = vec![""; data.biome_definitions.len()];
        encode_string_table(&empty_refs)
    } else {
        let refs: Vec<&str> = data.biome_names.iter().map(String::as_str).collect();
        encode_string_table(&refs)
    };

    let block_behaviors_owned;
    let block_behaviors_slice = if data.block_behaviors.is_empty() {
        block_behaviors_owned = vec![BlockBehaviorDefinition::default(); data.block_registry.len()];
        block_behaviors_owned.as_slice()
    } else {
        data.block_behaviors.as_slice()
    };

    let fluid_name_refs: Vec<&str> = data.fluid_names.iter().map(String::as_str).collect();
    let fluid_names_bytes = encode_string_table(&fluid_name_refs);

    let block_tags_bytes = encode_pair_strings(
        data.block_tags
            .iter()
            .map(|entry| (entry.tag_name.as_str(), entry.block_name.as_str())),
    );
    let mob_species_bytes = encode_pair_strings(
        data.mob_species
            .iter()
            .map(|entry| (entry.species_name.as_str(), entry.json_source.as_str())),
    );
    let mob_rigs_bytes = encode_pair_strings(
        data.mob_rigs
            .iter()
            .map(|entry| (entry.rig_name.as_str(), entry.json_source.as_str())),
    );
    let blockbench_models_bytes = encode_pair_strings(
        data.blockbench_models
            .iter()
            .map(|entry| (entry.model_name.as_str(), entry.json_source.as_str())),
    );
    let entity_prefabs_bytes = encode_entity_prefabs_section(&data.entity_prefabs);
    let mob_tags_bytes = encode_pair_strings(
        data.mob_tags
            .iter()
            .map(|entry| (entry.tag_name.as_str(), entry.species_name.as_str())),
    );
    let structure_tags_bytes = encode_pair_strings(
        data.structure_tags
            .iter()
            .map(|entry| (entry.tag_name.as_str(), entry.structure_name.as_str())),
    );
    let block_rules_bytes = encode_pair_strings(
        data.block_rules
            .iter()
            .map(|entry| (entry.block_name.as_str(), entry.json_source.as_str())),
    );
    let world_tickers_bytes = encode_pair_strings(
        data.world_tickers
            .iter()
            .map(|entry| (entry.ticker_name.as_str(), entry.json_source.as_str())),
    );
    let wfc_rules_bytes = encode_pair_strings(
        data.wfc_rules
            .iter()
            .map(|entry| (entry.structure_name.as_str(), entry.json_source.as_str())),
    );
    let vegetation_rules_bytes = encode_pair_strings(
        data.vegetation_rules
            .iter()
            .map(|entry| (entry.species_name.as_str(), entry.json_source.as_str())),
    );
    let biome_properties_bytes = if data.biome_properties.is_empty() {
        let empty_refs = vec![""; data.biome_definitions.len() * 2];
        encode_string_table(&empty_refs)
    } else {
        encode_pair_strings(
            data.biome_properties
                .iter()
                .map(|entry| (entry.name.as_str(), entry.json_source.as_str())),
        )
    };
    let particle_effects_bytes = encode_pair_strings(
        data.particle_effects
            .iter()
            .map(|entry| (entry.name.as_str(), entry.json_source.as_str())),
    );
    let structure_properties_bytes = if data.structure_properties.is_empty() {
        let empty_refs = vec![""; data.structure_definitions.len() * 2];
        encode_string_table(&empty_refs)
    } else {
        encode_pair_strings(
            data.structure_properties
                .iter()
                .map(|entry| (entry.name.as_str(), entry.json_source.as_str())),
        )
    };
    let ui_screens_bytes = encode_pair_strings(
        data.ui_screens
            .iter()
            .map(|entry| (entry.name.as_str(), entry.json_source.as_str())),
    );
    let ui_styles_bytes = encode_pair_strings(
        data.ui_styles
            .iter()
            .map(|entry| (entry.name.as_str(), entry.json_source.as_str())),
    );
    let ui_patches_bytes = encode_pair_strings(
        data.ui_patches
            .iter()
            .map(|entry| (entry.name.as_str(), entry.json_source.as_str())),
    );
    let ui_textures_bytes = encode_binary_entries(
        data.ui_textures
            .iter()
            .map(|entry| (entry.name.as_str(), entry.png_bytes.as_slice())),
    );
    let ui_fonts_bytes = encode_binary_entries(
        data.ui_fonts
            .iter()
            .map(|entry| (entry.name.as_str(), entry.font_bytes.as_slice())),
    );
    let cave_config_bytes = data.cave_config_json.as_bytes();
    let underground_biomes_bytes = data.underground_biomes_json.as_bytes();
    let ore_rules_bytes = encode_pair_strings(
        data.ore_rules
            .iter()
            .map(|entry| (entry.ore_name.as_str(), entry.json_source.as_str())),
    );
    let sound_events_bytes = encode_named_sources(&data.audio.events);
    let acoustic_materials_bytes = encode_named_sources(&data.audio.materials);
    let sound_patches_bytes = encode_named_sources(&data.audio.patches);
    let audio_zones_bytes = encode_named_sources(&data.audio.zones);
    let sound_assets_bytes = encode_binary_entries(
        data.audio
            .assets
            .iter()
            .map(|(name, ogg_bytes)| (name.as_str(), ogg_bytes.as_slice())),
    );

    let biome_globals_bytes = bytemuck::bytes_of(&data.biome_globals);
    let section_payloads: [&[u8]; VPACK_SECTION_COUNT] = [
        &mod_manifests_bytes,
        &block_names_bytes,
        bytemuck::cast_slice(&data.block_registry),
        bytemuck::cast_slice(&data.block_physics),
        bytemuck::cast_slice(&data.mesh_templates),
        bytemuck::cast_slice(&data.heavy_templates),
        bytemuck::cast_slice(&data.template_meshlets),
        bytemuck::cast_slice(&data.template_vertices),
        bytemuck::cast_slice(&data.template_colors),
        bytemuck::cast_slice(&data.template_triangles),
        bytemuck::cast_slice(&data.template_uvs),
        bytemuck::cast_slice(&data.sparse_descriptors),
        bytemuck::cast_slice(&data.sparse_bitmasks),
        bytemuck::cast_slice(&data.sparse_palettes),
        &data.sparse_colors,
        bytemuck::cast_slice(&data.emitter_definitions),
        biome_globals_bytes,
        bytemuck::cast_slice(&data.biome_definitions),
        bytemuck::cast_slice(&data.biome_noise_layers),
        &data.texture_mip_chain.pixels,
        bytemuck::cast_slice(&data.structure_definitions),
        &structure_names_bytes,
        &structure_handlers_bytes,
        bytemuck::cast_slice(&data.structure_voxels),
        bytemuck::cast_slice(&data.structure_palette_entries),
        bytemuck::cast_slice(&data.structure_params),
        bytemuck::cast_slice(&data.biome_structures),
        &wasm_modules_bytes,
        &worldgen_modules_bytes,
        &worldgen_config_bytes,
        &biome_generators_bytes,
        &data.biome_custom_params,
        &worldgen_graphs_bytes,
        bytemuck::cast_slice(block_behaviors_slice),
        &ecs_wasm_modules_bytes,
        &block_tags_bytes,
        &mob_species_bytes,
        &mob_rigs_bytes,
        &blockbench_models_bytes,
        &entity_prefabs_bytes,
        &mob_tags_bytes,
        &structure_tags_bytes,
        &block_rules_bytes,
        &world_tickers_bytes,
        &fluid_names_bytes,
        bytemuck::cast_slice(&data.fluid_definitions),
        &wfc_rules_bytes,
        &vegetation_rules_bytes,
        &biome_names_bytes,
        &biome_properties_bytes,
        &particle_effects_bytes,
        &structure_properties_bytes,
        &ui_screens_bytes,
        &ui_styles_bytes,
        &ui_patches_bytes,
        &ui_textures_bytes,
        &ui_fonts_bytes,
        cave_config_bytes,
        underground_biomes_bytes,
        &ore_rules_bytes,
        &sound_events_bytes,
        &acoustic_materials_bytes,
        &sound_patches_bytes,
        &audio_zones_bytes,
        &sound_assets_bytes,
    ];

    let mut sections = [VpackSection::default(); VPACK_SECTION_COUNT];
    let mut cursor = align_up_16(VPACK_HEADER_BYTES as u64);
    for (section_index, payload) in section_payloads.iter().enumerate() {
        sections[section_index] = VpackSection {
            offset: cursor,
            size: payload.len() as u64,
        };
        cursor = align_up_16(cursor + payload.len() as u64);
    }

    let mut output = vec![0u8; cursor as usize];
    for (section_index, payload) in section_payloads.iter().enumerate() {
        if !payload.is_empty() {
            let start = sections[section_index].offset as usize;
            output[start..start + payload.len()].copy_from_slice(payload);
        }
    }

    let payload_crc32 = crc32fast::hash(&output[VPACK_HEADER_BYTES..]);
    let mut header_bytes = Vec::with_capacity(VPACK_HEADER_BYTES);
    header_bytes.extend_from_slice(&VPCK_MAGIC);
    header_bytes.extend_from_slice(&VPCK_VERSION.to_le_bytes());
    header_bytes.extend_from_slice(&0u32.to_le_bytes());
    header_bytes.extend_from_slice(&payload_crc32.to_le_bytes());
    header_bytes.extend_from_slice(&cursor.to_le_bytes());
    for count in [
        data.mods.len() as u32,
        data.block_registry.len() as u32,
        data.mesh_templates.len() as u32,
        data.heavy_templates.len() as u32,
        data.template_meshlets.len() as u32,
        data.template_vertices.len() as u32,
        data.template_triangles.len() as u32,
        data.template_uvs.len() as u32,
        data.sparse_bitmasks.len() as u32,
        data.sparse_palettes.len() as u32,
        data.sparse_colors.len() as u32,
        data.emitter_definitions.len() as u32,
        data.biome_definitions.len() as u32,
        data.biome_noise_layers.len() as u32,
        data.structure_definitions.len() as u32,
        data.structure_voxels.len() as u32,
        data.structure_palette_entries.len() as u32,
        data.structure_params.len() as u32,
        data.biome_structures.len() as u32,
        data.wasm_modules.len() as u32,
        data.worldgen_modules.len() as u32,
        data.worldgen_graphs.len() as u32,
        data.ecs_wasm_modules.len() as u32,
        data.block_tags.len() as u32,
        data.mob_species.len() as u32,
        data.mob_rigs.len() as u32,
        data.blockbench_models.len() as u32,
        data.entity_prefabs.len() as u32,
        data.mob_tags.len() as u32,
        data.structure_tags.len() as u32,
        data.block_rules.len() as u32,
        data.world_tickers.len() as u32,
        data.fluid_definitions.len() as u32,
        data.wfc_rules.len() as u32,
        data.vegetation_rules.len() as u32,
        data.particle_effects.len() as u32,
        data.ui_screens.len() as u32,
        data.ui_styles.len() as u32,
        data.ui_patches.len() as u32,
        data.ui_textures.len() as u32,
        data.ui_fonts.len() as u32,
        data.ore_rules.len() as u32,
        data.audio.events.len() as u32,
        data.audio.materials.len() as u32,
        data.audio.patches.len() as u32,
        data.audio.zones.len() as u32,
        data.audio.assets.len() as u32,
        data.texture_mip_chain.width,
        data.texture_mip_chain.height,
        data.texture_mip_chain.layers,
        data.texture_mip_chain.level_count,
    ] {
        header_bytes.extend_from_slice(&count.to_le_bytes());
    }
    header_bytes.extend_from_slice(&data.texture_mip_chain.total_bytes.to_le_bytes());
    for level_info in &data.texture_mip_chain.levels {
        header_bytes.extend_from_slice(&level_info.width.to_le_bytes());
        header_bytes.extend_from_slice(&level_info.height.to_le_bytes());
        header_bytes.extend_from_slice(&level_info.offset.to_le_bytes());
        header_bytes.extend_from_slice(&level_info.size.to_le_bytes());
    }
    for section in &sections {
        header_bytes.extend_from_slice(&section.offset.to_le_bytes());
        header_bytes.extend_from_slice(&section.size.to_le_bytes());
    }
    debug_assert_eq!(header_bytes.len(), VPACK_HEADER_BYTES);
    output[..VPACK_HEADER_BYTES].copy_from_slice(&header_bytes);

    Ok(output)
}

fn align_up_16(value: u64) -> u64 {
    (value + 15) & !15
}

fn encode_string_table(values: &[&str]) -> Vec<u8> {
    let total_bytes: usize = values.iter().map(|value| 4 + value.len()).sum();
    let mut output = Vec::with_capacity(total_bytes);
    for value in values {
        output.extend_from_slice(&(value.len() as u32).to_le_bytes());
        output.extend_from_slice(value.as_bytes());
    }
    output
}

fn encode_pair_strings<'a>(pairs: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<u8> {
    let mut flattened = Vec::new();
    for (first, second) in pairs {
        flattened.push(first);
        flattened.push(second);
    }
    encode_string_table(&flattened)
}

fn encode_named_sources(entries: &[(String, String)]) -> Vec<u8> {
    encode_pair_strings(
        entries
            .iter()
            .map(|(name, json_source)| (name.as_str(), json_source.as_str())),
    )
}

fn encode_binary_entries<'a>(entries: impl Iterator<Item = (&'a str, &'a [u8])>) -> Vec<u8> {
    let mut output = Vec::new();
    for (name, data) in entries {
        output.extend_from_slice(&(name.len() as u32).to_le_bytes());
        output.extend_from_slice(name.as_bytes());
        output.extend_from_slice(&(data.len() as u32).to_le_bytes());
        output.extend_from_slice(data);
    }
    output
}

fn encode_wasm_modules_section(modules: &[VpackWasmModule]) -> Result<Vec<u8>, VpackError> {
    let mut output = Vec::new();
    for module in modules {
        if !has_wasm_magic(&module.wasm_bytes) {
            return Err(VpackError::MalformedWasmTable);
        }
        output.extend_from_slice(&(module.handler_name.len() as u32).to_le_bytes());
        output.extend_from_slice(module.handler_name.as_bytes());
        output.extend_from_slice(&(module.wasm_bytes.len() as u32).to_le_bytes());
        output.extend_from_slice(&module.wasm_bytes);
    }
    Ok(output)
}

fn encode_ecs_wasm_modules_section(modules: &[VpackEcsWasmModule]) -> Result<Vec<u8>, VpackError> {
    let mut output = Vec::new();
    for module in modules {
        if !has_wasm_magic(&module.wasm_bytes) {
            return Err(VpackError::MalformedWasmTable);
        }
        output.extend_from_slice(&(module.mod_id.len() as u32).to_le_bytes());
        output.extend_from_slice(module.mod_id.as_bytes());
        output.extend_from_slice(&(module.module_name.len() as u32).to_le_bytes());
        output.extend_from_slice(module.module_name.as_bytes());
        output.extend_from_slice(&(module.wasm_bytes.len() as u32).to_le_bytes());
        output.extend_from_slice(&module.wasm_bytes);
    }
    Ok(output)
}

fn encode_entity_prefabs_section(prefabs: &[VpackEntityPrefab]) -> Vec<u8> {
    let mut output = Vec::new();
    for prefab in prefabs {
        output.push(prefab.target_kind);
        output.extend_from_slice(&[0u8; 3]);
        output.extend_from_slice(&prefab.target_id.to_le_bytes());
        output.extend_from_slice(&(prefab.component_name.len() as u32).to_le_bytes());
        output.extend_from_slice(prefab.component_name.as_bytes());
        output.extend_from_slice(&(prefab.raw_bytes.len() as u32).to_le_bytes());
        output.extend_from_slice(&prefab.raw_bytes);
    }
    output
}
