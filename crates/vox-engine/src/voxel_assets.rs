use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use thiserror::Error;
use tracing::info;
use vox_vpack::atmosphere::{BiomeAtmosphere, compile_biome_atmospheres};
use vox_vpack::audio::{AudioCatalog, AudioError, AudioNames, AudioSources};
use vox_vpack::particles::{ParticleCatalog, ParticleEmitter, ParticleError};
use vox_vpack::mob_spawn_rules::{MobSpawnCatalog, MobSpawnRules};
use vox_vpack::caves::CompiledCaveConfig;
use vox_vpack::ores::{CompiledOreRules, OreCatalog};
use vox_vpack::terrain_fit::{
    CompiledStructureRoads, CompiledTerrainFit, compile_structure_properties,
};
use vox_vpack::underground::CompiledUndergroundBiomes;
use vox_vpack::vegetation::{VegetationCatalog, VegetationRules};
use vox_vpack::{
    CompiledNoiseGraphs, MAX_STRUCTURE_EXTENT_XZ, MAX_STRUCTURE_EXTENT_Y,
    PHYSICS_DEFAULT_RESTITUTION, PHYSICS_FLAG_BLOCKING, PHYSICS_FLAG_HITTABLE,
    PHYSICS_FLAG_SUBVOXEL_EXACT, PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB,
    STRUCTURE_KEY_CAPACITY, STRUCTURE_KIND_PROCEDURAL, STRUCTURE_KIND_STATIC, STRUCTURE_KIND_WFC,
    VpackBlockRule,
    VpackBlockTag, VpackBlockbenchModel, VpackData, VpackEntityPrefab, VpackMobRig,
    VpackMobSpecies, VpackMobTag, VpackStructureTag, VpackWorldTicker, decode_vpack,
};

use crate::audio_loader::SoundAsset;
use crate::structure_wfc::{WfcArea, build_wfc_areas};
use crate::voxel_types::{
    BLOCK_DEFINITION_FLAG_NON_SOLID, BLOCK_DEFINITION_FLAG_SUBVOXEL, BiomeDefinition, BiomeGlobals, BiomeNoiseLayer,
    BiomeStructureEntry, BlockBehaviorDefinition, BlockDefinition, HeavyTemplate,
    LightEmitterDefinition, MeshTemplate, PhysicsDefinition, SparseTemplateDescriptor,
    StructureDefinition, StructurePaletteEntry, StructureParam, SubvoxelCollisionMode, TemplateMeshlet, TextureMipChain,
    VpackEcsWasmModule, VpackModInfo, VpackWasmModule, VpackWorldgenConfig, VpackWorldgenModule,
};

pub const ASSETS_DEFAULT_PACK_PATH: &str = "game.vpack";

#[derive(Debug, Error)]
pub enum AssetsError {
    #[error("arquivo .vpack nao encontrado em '{path}': {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: falha ao decodificar .vpack: {message}")]
    Decode { path: String, message: String },
    #[error("{path}: validacao de estrutura/bioma falhou: {message}")]
    Validation { path: String, message: String },
}

#[derive(Clone, Debug, Default)]
pub struct VoxelBiomes {
    pub loaded: bool,
    pub globals: BiomeGlobals,
    pub biomes: Vec<BiomeDefinition>,
    pub layers: Vec<BiomeNoiseLayer>,
    pub names: Vec<String>,
}

#[derive(Debug, Default)]
pub struct VoxelAssets {
    pub loaded: bool,
    pub pack_path: String,
    pub mods: Vec<VpackModInfo>,
    pub templates: Vec<MeshTemplate>,
    pub heavy_templates: Vec<HeavyTemplate>,
    pub meshlets: Vec<TemplateMeshlet>,
    pub vertices: Vec<[f32; 4]>,
    pub colors: Vec<u32>,
    pub triangles: Vec<u32>,
    pub uvs: Vec<[f32; 2]>,
    pub registry: Vec<BlockDefinition>,
    pub block_names: Vec<String>,
    pub block_physics: Vec<PhysicsDefinition>,
    pub block_behaviors: Vec<BlockBehaviorDefinition>,
    pub block_tags: Vec<VpackBlockTag>,
    pub mob_tags: Vec<VpackMobTag>,
    pub structure_tags: Vec<VpackStructureTag>,
    pub block_rules: Vec<VpackBlockRule>,
    pub world_tickers: Vec<VpackWorldTicker>,
    pub mob_species: Vec<VpackMobSpecies>,
    pub mob_rigs: Vec<VpackMobRig>,
    pub blockbench_models: Vec<VpackBlockbenchModel>,
    pub entity_prefabs: Vec<VpackEntityPrefab>,
    pub block_prefabs_by_id: std::collections::HashMap<u32, Vec<VpackEntityPrefab>>,
    pub mob_prefabs_by_id: std::collections::HashMap<u32, Vec<VpackEntityPrefab>>,
    pub structure_prefabs_by_id: std::collections::HashMap<u32, Vec<VpackEntityPrefab>>,
    pub texture_width: u32,
    pub texture_height: u32,
    pub texture_layers: u32,
    pub texture_mip_chain: TextureMipChain,
    pub sparse_descriptors: Vec<SparseTemplateDescriptor>,
    pub sparse_bitmasks: Vec<u32>,
    pub sparse_palettes: Vec<u32>,
    pub sparse_colors: Vec<u8>,
    pub emitter_definitions: Vec<LightEmitterDefinition>,
    pub emitter_count: u32,
    pub fluid_names: Vec<String>,
    pub fluid_definitions: Vec<vox_vpack::FluidDefinition>,
    pub structure_definitions: Vec<StructureDefinition>,
    pub structure_names: Vec<String>,
    pub structure_handlers: Vec<String>,
    pub structure_voxels: Vec<u32>,
    pub structure_palette_entries: Vec<StructurePaletteEntry>,
    pub structure_params: Vec<StructureParam>,
    pub structure_terrain_fits: Vec<CompiledTerrainFit>,
    pub structure_roads: Vec<Option<CompiledStructureRoads>>,
    pub(crate) wfc_areas: Vec<Option<Arc<WfcArea>>>,
    pub biome_structures: Vec<BiomeStructureEntry>,
    pub vegetation_rules: Arc<VegetationRules>,
    pub cave_config: Arc<CompiledCaveConfig>,
    pub underground_biomes: Arc<CompiledUndergroundBiomes>,
    pub ore_rules: Arc<CompiledOreRules>,
    pub biome_atmospheres: Arc<[BiomeAtmosphere]>,
    pub particle_catalog: Arc<ParticleCatalog>,
    pub block_particle_emitters: Arc<std::collections::HashMap<u16, Vec<ParticleEmitter>>>,
    pub mob_particle_emitters: Arc<std::collections::HashMap<String, Vec<ParticleEmitter>>>,
    pub mob_spawn_rules: Arc<MobSpawnRules>,
    pub(crate) audio_catalog: Arc<AudioCatalog>,
    pub(crate) sound_assets: Vec<SoundAsset>,
    pub wasm_modules: Vec<VpackWasmModule>,
    pub ecs_wasm_modules: Vec<VpackEcsWasmModule>,
    pub worldgen_modules: Vec<VpackWorldgenModule>,
    pub worldgen_config: VpackWorldgenConfig,
    pub biome_generators: Vec<String>,
    pub biome_custom_params: Vec<u8>,
    pub compiled_noise_graphs: CompiledNoiseGraphs,
    pub can_use_cpu_worldgen_parity: bool,
    pub biomes: VoxelBiomes,
    pub ui_bundle: vox_ui::UiBundle,
    pub stats_load_ms: f64,
    pub stats_file_bytes: u64,
}

struct CompiledAtmosphere {
    biomes: Arc<[BiomeAtmosphere]>,
    particles: Arc<ParticleCatalog>,
    block_emitters: Arc<std::collections::HashMap<u16, Vec<ParticleEmitter>>>,
    mob_emitters: Arc<std::collections::HashMap<String, Vec<ParticleEmitter>>>,
}

impl VoxelAssets {
    pub(crate) fn wind_permeable_blocks(&self) -> Arc<[bool]> {
        self.registry
            .iter()
            .map(BlockDefinition::moves_with_wind)
            .collect()
    }

    pub fn load(path: &Path) -> Result<Self, AssetsError> {
        let _zone = vox_tracy::zone_span("vpack_load");
        let load_start = Instant::now();
        let target_path = path.to_string_lossy().into_owned();

        let raw_bytes = fs::read(path).map_err(|source| AssetsError::Io {
            path: target_path.clone(),
            source,
        })?;

        let decoded = {
            let _validate_zone = vox_tracy::zone_span("vpack_validate");
            decode_vpack(&raw_bytes).map_err(|error| AssetsError::Decode {
                path: target_path.clone(),
                message: error.to_string(),
            })?
        };
        let chain = &decoded.texture_mip_chain;
        let expected_mips =
            crate::texture_mips::texture_mip_chain_level_count(chain.width, chain.height, 0, true);
        if chain.width < crate::texture_mips::MIN_SAFE_TEXTURE_DIMENSION
            || chain.height < crate::texture_mips::MIN_SAFE_TEXTURE_DIMENSION
            || chain.level_count < expected_mips
        {
            tracing::warn!(
                "BLK-42 guarda de textura: {}x{} mips={} (esperado >= {}x{} com {} mips)",
                chain.width,
                chain.height,
                chain.level_count,
                crate::texture_mips::MIN_SAFE_TEXTURE_DIMENSION,
                crate::texture_mips::MIN_SAFE_TEXTURE_DIMENSION,
                expected_mips
            );
        }
        validate_vpack_structure_bounds(&decoded, &target_path)?;
        let wfc_areas = build_wfc_areas(
            &decoded.structure_definitions,
            &decoded.structure_names,
            &decoded.wfc_rules,
        )
        .map_err(|message| AssetsError::Validation {
            path: target_path.clone(),
            message,
        })?;

        let vegetation_rules = VegetationRules::compile(
            &decoded.vegetation_rules,
            &VegetationCatalog {
                block_names: &decoded.block_names,
                block_tags: &decoded.block_tags,
                structure_names: &decoded.structure_names,
                biome_count: decoded.biome_definitions.len(),
            },
        )
        .map(Arc::new)
        .map_err(|error| AssetsError::Validation {
            path: target_path.clone(),
            message: error.to_string(),
        })?;

        let atmosphere = compile_atmosphere(&decoded).map_err(|error| AssetsError::Validation {
            path: target_path.clone(),
            message: error.to_string(),
        })?;

        let audio_catalog = compile_audio(&decoded).map_err(|error| AssetsError::Validation {
            path: target_path.clone(),
            message: error.to_string(),
        })?;

        if let Some(air_physics) = decoded.block_physics.first()
            && air_physics.flags != 0
        {
            return Err(AssetsError::Validation {
                path: target_path,
                message: "tabela fisica: id 0 (AR) deve ser nao-bloqueante e nao-atingivel"
                    .to_owned(),
            });
        }

        let stats_load_ms = load_start.elapsed().as_secs_f64() * 1000.0;
        let stats_file_bytes = raw_bytes.len() as u64;
        let texture_width = decoded.texture_mip_chain.width;
        let texture_height = decoded.texture_mip_chain.height;
        let texture_layers = decoded.texture_mip_chain.layers;
        let emitter_count = decoded.emitter_definitions.len() as u32;
        let (fluid_names, fluid_definitions) = if decoded.fluid_definitions.len() > 1 {
            (decoded.fluid_names.clone(), decoded.fluid_definitions.clone())
        } else {
            (
                vec!["core:empty".to_owned(), "core:water".to_owned()],
                vec![
                    vox_vpack::FluidDefinition::default(),
                    vox_vpack::default_water_fluid_definition(),
                ],
            )
        };

        let compiled_noise_graphs =
            decoded
                .compile_noise_graphs()
                .map_err(|error| AssetsError::Validation {
                    path: target_path.clone(),
                    message: format!("falha ao compilar grafos de ruido: {}", error),
                })?;

        let cave_config = CompiledCaveConfig::from_json_or_default(
            &decoded.cave_config_json,
            &compiled_noise_graphs,
        )
        .map(Arc::new)
        .map_err(|error| AssetsError::Validation {
            path: target_path.clone(),
            message: error.to_string(),
        })?;

        let underground_biomes = CompiledUndergroundBiomes::from_json_or_fallback(
            &decoded.underground_biomes_json,
            &decoded.biome_definitions,
            decoded.biome_globals.num_biomas as usize,
            &compiled_noise_graphs,
        )
        .map(Arc::new)
        .map_err(|error| AssetsError::Validation {
            path: target_path.clone(),
            message: error.to_string(),
        })?;

        let ore_rules = CompiledOreRules::compile(
            &decoded.ore_rules,
            &OreCatalog {
                block_names: &decoded.block_names,
                block_tags: &decoded.block_tags,
                biome_names: &decoded.biome_names,
            },
        )
        .map(Arc::new)
        .map_err(|error| AssetsError::Validation {
            path: target_path.clone(),
            message: error.to_string(),
        })?;
        let can_use_cpu_worldgen_parity = supports_cpu_worldgen_parity(
            &decoded.worldgen_config.pipeline_name,
            &decoded.worldgen_config.default_biome_generator,
            &decoded.biome_generators,
        );

        let mob_spawn_rules = MobSpawnRules::compile(
            &decoded.mob_species,
            &MobSpawnCatalog {
                biome_names: &decoded.biome_names,
                biome_count: decoded.biome_definitions.len(),
                block_names: &decoded.block_names,
                block_tags: &decoded.block_tags,
            },
        )
        .map(Arc::new)
        .map_err(|error| AssetsError::Validation {
            path: target_path.clone(),
            message: error.to_string(),
        })?;

        let biomes = VoxelBiomes {
            loaded: true,
            globals: decoded.biome_globals,
            biomes: decoded.biome_definitions,
            layers: decoded.biome_noise_layers,
            names: decoded.biome_names,
        };

        let mut block_prefabs_by_id: std::collections::HashMap<u32, Vec<VpackEntityPrefab>> =
            std::collections::HashMap::new();
        let mut mob_prefabs_by_id: std::collections::HashMap<u32, Vec<VpackEntityPrefab>> =
            std::collections::HashMap::new();
        let mut structure_prefabs_by_id: std::collections::HashMap<u32, Vec<VpackEntityPrefab>> =
            std::collections::HashMap::new();
        for prefab in &decoded.entity_prefabs {
            match prefab.target_kind {
                vox_vpack::ENTITY_PREFAB_TARGET_BLOCK => {
                    block_prefabs_by_id
                        .entry(prefab.target_id)
                        .or_default()
                        .push(prefab.clone());
                }
                vox_vpack::ENTITY_PREFAB_TARGET_MOB => {
                    mob_prefabs_by_id
                        .entry(prefab.target_id)
                        .or_default()
                        .push(prefab.clone());
                }
                vox_vpack::ENTITY_PREFAB_TARGET_STRUCTURE => {
                    structure_prefabs_by_id
                        .entry(prefab.target_id)
                        .or_default()
                        .push(prefab.clone());
                }
                _ => {}
            }
        }

        let mut structure_terrain_fits = vec![CompiledTerrainFit::default(); decoded.structure_definitions.len()];
        let mut structure_roads = vec![None; decoded.structure_definitions.len()];
        for (index, props) in decoded.structure_properties.iter().enumerate() {
            if index < structure_terrain_fits.len() {
                let (fit, roads) = compile_structure_properties(
                    &props.json_source,
                    &decoded.block_names,
                    &biomes.names,
                );
                structure_terrain_fits[index] = fit;
                structure_roads[index] = roads;
            }
        }

        let ui_bundle = vox_ui::UiBundle {
            screens: decoded
                .ui_screens
                .into_iter()
                .map(|entry| (entry.name, entry.json_source))
                .collect(),
            styles: decoded
                .ui_styles
                .into_iter()
                .map(|entry| (entry.name, entry.json_source))
                .collect(),
            patches: decoded
                .ui_patches
                .into_iter()
                .map(|entry| (entry.name, entry.json_source))
                .collect(),
            textures: decoded
                .ui_textures
                .into_iter()
                .map(|entry| (entry.name, entry.png_bytes))
                .collect(),
            fonts: decoded
                .ui_fonts
                .into_iter()
                .map(|entry| (entry.name, entry.font_bytes))
                .collect(),
        };
        let composed_ui =
            vox_ui::compose_ui_bundle(&ui_bundle).map_err(|error| AssetsError::Validation {
                path: target_path.clone(),
                message: format!("UI invalida: {error}"),
            })?;
        for warning in &composed_ui.warnings {
            tracing::warn!("UI aviso em '{}': {}", target_path, warning);
        }

        let assets = Self {
            loaded: true,
            pack_path: target_path.clone(),
            mods: decoded.mods,
            templates: decoded.mesh_templates,
            heavy_templates: decoded.heavy_templates,
            meshlets: decoded.template_meshlets,
            vertices: decoded.template_vertices,
            colors: decoded.template_colors,
            triangles: decoded.template_triangles,
            uvs: decoded.template_uvs,
            registry: decoded.block_registry,
            block_names: decoded.block_names,
            block_physics: decoded.block_physics,
            block_behaviors: decoded.block_behaviors,
            block_tags: decoded.block_tags,
            mob_tags: decoded.mob_tags,
            structure_tags: decoded.structure_tags,
            block_rules: decoded.block_rules,
            world_tickers: decoded.world_tickers,
            mob_species: decoded.mob_species,
            mob_rigs: decoded.mob_rigs,
            blockbench_models: decoded.blockbench_models,
            entity_prefabs: decoded.entity_prefabs,
            block_prefabs_by_id,
            mob_prefabs_by_id,
            structure_prefabs_by_id,
            texture_width,
            texture_height,
            texture_layers,
            texture_mip_chain: decoded.texture_mip_chain,
            sparse_descriptors: decoded.sparse_descriptors,
            sparse_bitmasks: decoded.sparse_bitmasks,
            sparse_palettes: decoded.sparse_palettes,
            sparse_colors: decoded.sparse_colors,
            emitter_definitions: decoded.emitter_definitions,
            emitter_count,
            fluid_names,
            fluid_definitions,
            structure_definitions: decoded.structure_definitions,
            structure_names: decoded.structure_names,
            structure_handlers: decoded.structure_handlers,
            structure_voxels: decoded.structure_voxels,
            structure_palette_entries: decoded.structure_palette_entries,
            structure_params: decoded.structure_params,
            structure_terrain_fits,
            structure_roads,
            wfc_areas,
            biome_structures: decoded.biome_structures,
            vegetation_rules,
            cave_config,
            underground_biomes,
            ore_rules,
            biome_atmospheres: atmosphere.biomes,
            particle_catalog: atmosphere.particles,
            block_particle_emitters: atmosphere.block_emitters,
            mob_particle_emitters: atmosphere.mob_emitters,
            mob_spawn_rules,
            audio_catalog: Arc::new(audio_catalog),
            sound_assets: decoded
                .audio
                .assets
                .into_iter()
                .map(|(name, bytes)| SoundAsset {
                    name,
                    data: bytes.into(),
                })
                .collect(),
            wasm_modules: decoded.wasm_modules,
            ecs_wasm_modules: decoded.ecs_wasm_modules,
            worldgen_modules: decoded.worldgen_modules,
            worldgen_config: decoded.worldgen_config,
            biome_generators: decoded.biome_generators,
            biome_custom_params: decoded.biome_custom_params,
            compiled_noise_graphs,
            can_use_cpu_worldgen_parity,
            biomes,
            ui_bundle,
            stats_load_ms,
            stats_file_bytes,
        };

        info!(
            ".vpack carregado de '{}' ({} bytes em {:.2} ms) — {} mods, {} blocos, {} malhas, {} texturas ({}x{}x{}, {} mips pre-gerados), {} emissores, {} biomas ({} camadas), {} estruturas ({} entradas de bioma), {} modulos wasm, {} modulos ecs wasm",
            target_path,
            assets.stats_file_bytes,
            assets.stats_load_ms,
            assets.mods.len(),
            assets.registry.len().saturating_sub(1),
            assets.templates.len().saturating_sub(1),
            assets.texture_layers,
            assets.texture_width,
            assets.texture_height,
            assets.texture_layers,
            assets.texture_mip_chain.level_count,
            assets.emitter_definitions.len().saturating_sub(1),
            assets.biomes.biomes.len(),
            assets.biomes.layers.len(),
            assets.structure_definitions.len(),
            assets.biome_structures.len(),
            assets.wasm_modules.len(),
            assets.ecs_wasm_modules.len()
        );

        Ok(assets)
    }

    pub fn block_prefabs(&self, block_id: u32) -> &[VpackEntityPrefab] {
        self.block_prefabs_by_id
            .get(&block_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn mob_prefabs(&self, species_id: u16) -> &[VpackEntityPrefab] {
        self.mob_prefabs_by_id
            .get(&(species_id as u32))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn structure_prefabs(&self, structure_id: u32) -> &[VpackEntityPrefab] {
        self.structure_prefabs_by_id
            .get(&structure_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn has_any_block_prefabs(&self) -> bool {
        !self.block_prefabs_by_id.is_empty()
    }

    pub fn blocks_with_tag(&self, tag: &str) -> Vec<u16> {
        let mut ids = Vec::new();
        for entry in &self.block_tags {
            if entry.tag_name == tag {
                for (index, name) in self.block_names.iter().enumerate().skip(1) {
                    if name == &entry.block_name {
                        ids.push(index as u16);
                        break;
                    }
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub fn blocks_with_tag_hash(&self, tag_hash: u64) -> Vec<u16> {
        let mut ids = Vec::new();
        for entry in &self.block_tags {
            if fnv1a_64_tag(&entry.tag_name) == tag_hash {
                for (index, name) in self.block_names.iter().enumerate().skip(1) {
                    if name == &entry.block_name {
                        ids.push(index as u16);
                        break;
                    }
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub fn mobs_with_tag(&self, tag: &str) -> Vec<u16> {
        let mut ids = Vec::new();
        for entry in &self.mob_tags {
            if entry.tag_name == tag {
                for (index, species) in self.mob_species.iter().enumerate() {
                    if species.species_name == entry.species_name {
                        ids.push(index as u16);
                        break;
                    }
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub fn structures_with_tag(&self, tag: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        for entry in &self.structure_tags {
            if entry.tag_name == tag {
                for (index, name) in self.structure_names.iter().enumerate() {
                    if name == &entry.structure_name {
                        ids.push(index as u32);
                        break;
                    }
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub fn block_is_subvoxel(&self, block_id: u32) -> bool {
        if block_id == 0 {
            return false;
        }
        self.registry
            .get(block_id as usize)
            .map(|definition| (definition.flags & BLOCK_DEFINITION_FLAG_SUBVOXEL) != 0)
            .unwrap_or(false)
    }

    pub fn block_subvoxel_collision_mode(&self, block_id: u32) -> SubvoxelCollisionMode {
        let Some(physics) = self.block_physics.get(block_id as usize) else {
            return SubvoxelCollisionMode::None;
        };
        if (physics.flags & PHYSICS_FLAG_BLOCKING) == 0 {
            return SubvoxelCollisionMode::None;
        }
        if (physics.flags & PHYSICS_FLAG_SUBVOXEL_EXACT) != 0 {
            SubvoxelCollisionMode::Exact
        } else if (physics.flags & PHYSICS_FLAG_SUBVOXEL_TIGHT_AABB) != 0 {
            SubvoxelCollisionMode::TightAabb
        } else {
            SubvoxelCollisionMode::BoundingBox
        }
    }

    pub fn block_is_solid(&self, block_id: u32) -> bool {
        if block_id == 0 {
            return false;
        }
        if self.block_is_subvoxel(block_id) {
            return self.block_subvoxel_collision_mode(block_id)
                == SubvoxelCollisionMode::BoundingBox;
        }
        self.registry
            .get(block_id as usize)
            .map(|definition| (definition.flags & BLOCK_DEFINITION_FLAG_NON_SOLID) == 0)
            .unwrap_or(false)
    }

    pub fn block_is_blocking(&self, block_id: u32) -> bool {
        self.block_physics
            .get(block_id as usize)
            .map(|physics| (physics.flags & PHYSICS_FLAG_BLOCKING) != 0)
            .unwrap_or(false)
    }

    pub fn block_behavior(&self, block_id: u32) -> Option<BlockBehaviorDefinition> {
        self.block_behaviors.get(block_id as usize).copied()
    }

    pub fn block_is_hittable(&self, block_id: u32) -> bool {
        self.block_physics
            .get(block_id as usize)
            .map(|physics| (physics.flags & PHYSICS_FLAG_HITTABLE) != 0)
            .unwrap_or(false)
    }

    pub fn block_restitution(&self, block_id: u32) -> f32 {
        self.block_physics
            .get(block_id as usize)
            .map(|physics| physics.restitution)
            .unwrap_or(PHYSICS_DEFAULT_RESTITUTION)
    }

    pub fn release_upload_staging(&mut self) {
        self.heavy_templates.clear();
        self.heavy_templates.shrink_to_fit();
        self.meshlets.clear();
        self.meshlets.shrink_to_fit();
        self.colors.clear();
        self.colors.shrink_to_fit();
        self.triangles.clear();
        self.triangles.shrink_to_fit();
        self.sparse_bitmasks.clear();
        self.sparse_bitmasks.shrink_to_fit();
        self.sparse_palettes.clear();
        self.sparse_palettes.shrink_to_fit();
        self.sparse_colors.clear();
        self.sparse_colors.shrink_to_fit();
    }
}

fn supports_cpu_worldgen_parity(
    pipeline_name: &str,
    default_biome_generator: &str,
    biome_generators: &[String],
) -> bool {
    let pipeline_ok = matches!(
        pipeline_name.trim(),
        "CoreTopographicPipeline"
            | "core:CoreTopographicPipeline"
            | "CoreClimatePipeline"
            | "core:CoreClimatePipeline"
    );
    let default_trimmed = default_biome_generator.trim();
    let default_ok = default_trimmed.is_empty()
        || matches!(
            default_trimmed,
            "CoreLayeredBiomeGen" | "core:CoreLayeredBiomeGen"
        );
    let biomes_ok = biome_generators.iter().all(|generator| {
        let trimmed = generator.trim();
        trimmed.is_empty() || matches!(trimmed, "CoreLayeredBiomeGen" | "core:CoreLayeredBiomeGen")
    });
    pipeline_ok && default_ok && biomes_ok
}

fn compile_atmosphere(decoded: &VpackData) -> Result<CompiledAtmosphere, ParticleError> {
    let particles = ParticleCatalog::compile(&decoded.particle_effects)?;
    let base_heights: Vec<f32> = decoded
        .biome_definitions
        .iter()
        .map(|biome| biome.altura_base)
        .collect();
    let biomes = compile_biome_atmospheres(&decoded.biome_properties, &base_heights, &particles)?;
    let mut block_emitters = std::collections::HashMap::new();
    for rule in &decoded.block_rules {
        let emitters = particles.resolve_owner_json(&rule.block_name, &rule.json_source)?;
        let block_id = decoded
            .block_names
            .iter()
            .position(|name| name == &rule.block_name);
        if let Some(block_id) = block_id
            && !emitters.is_empty()
        {
            block_emitters.insert(block_id as u16, emitters);
        }
    }
    let mut mob_emitters = std::collections::HashMap::new();
    for species in &decoded.mob_species {
        let emitters = particles.resolve_owner_json(&species.species_name, &species.json_source)?;
        if !emitters.is_empty() {
            mob_emitters.insert(species.species_name.clone(), emitters);
        }
    }
    Ok(CompiledAtmosphere {
        biomes: biomes.into(),
        particles: Arc::new(particles),
        block_emitters: Arc::new(block_emitters),
        mob_emitters: Arc::new(mob_emitters),
    })
}

fn compile_audio(decoded: &VpackData) -> Result<AudioCatalog, AudioError> {
    let asset_names: Vec<String> = decoded
        .audio
        .assets
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    let structure_properties: Vec<(String, String)> = decoded
        .structure_properties
        .iter()
        .map(|properties| (properties.name.clone(), properties.json_source.clone()))
        .collect();
    let mobs: Vec<String> = decoded
        .mob_species
        .iter()
        .map(|species| species.species_name.clone())
        .collect();
    AudioCatalog::compile(
        &AudioSources {
            events: &decoded.audio.events,
            materials: &decoded.audio.materials,
            patches: &decoded.audio.patches,
            zones: &decoded.audio.zones,
            asset_names: &asset_names,
            structure_properties: &structure_properties,
        },
        &AudioNames {
            blocks: &decoded.block_names,
            block_tags: &decoded.block_tags,
            mobs: &mobs,
            fluids: &decoded.fluid_names,
            biomes: &decoded.biome_names,
            structures: &decoded.structure_names,
        },
    )
}

fn validate_vpack_structure_bounds(
    decoded: &VpackData,
    target_path: &str,
) -> Result<(), AssetsError> {
    if decoded.structure_names.len() != decoded.structure_definitions.len()
        || decoded.structure_handlers.len() != decoded.structure_definitions.len()
    {
        return Err(AssetsError::Validation {
            path: target_path.to_owned(),
            message: "tabelas de nomes/handlers de estruturas inconsistentes no .vpack".to_owned(),
        });
    }

    let block_count = decoded.block_registry.len() as u32;
    for (structure_index, definition) in decoded.structure_definitions.iter().enumerate() {
        if !matches!(definition.kind, STRUCTURE_KIND_STATIC | STRUCTURE_KIND_PROCEDURAL | STRUCTURE_KIND_WFC)
        {
            return Err(AssetsError::Validation {
                path: target_path.to_owned(),
                message: format!(
                    "estrutura {} possui kind invalido ({})",
                    structure_index, definition.kind
                ),
            });
        }

        let palette_end = definition.palette_offset as u64 + definition.palette_count as u64;
        if palette_end > decoded.structure_palette_entries.len() as u64 {
            return Err(AssetsError::Validation {
                path: target_path.to_owned(),
                message: format!("estrutura {} excede limites da paleta", structure_index),
            });
        }
        for entry in &decoded.structure_palette_entries
            [definition.palette_offset as usize..palette_end as usize]
        {
            if entry.key_length as usize > STRUCTURE_KEY_CAPACITY || entry.block_id >= block_count {
                return Err(AssetsError::Validation {
                    path: target_path.to_owned(),
                    message: format!(
                        "estrutura {} possui entrada de paleta invalida",
                        structure_index
                    ),
                });
            }
        }

        let param_end = definition.param_offset as u64 + definition.param_count as u64;
        if param_end > decoded.structure_params.len() as u64 {
            return Err(AssetsError::Validation {
                path: target_path.to_owned(),
                message: format!("estrutura {} excede limites de parametros", structure_index),
            });
        }
        for param in &decoded.structure_params[definition.param_offset as usize..param_end as usize]
        {
            if param.key_length as usize > STRUCTURE_KEY_CAPACITY {
                return Err(AssetsError::Validation {
                    path: target_path.to_owned(),
                    message: format!(
                        "estrutura {} possui parametro com key_length invalido",
                        structure_index
                    ),
                });
            }
        }

        if definition.kind == STRUCTURE_KIND_STATIC {
            if definition.size[0] == 0
                || definition.size[0] > MAX_STRUCTURE_EXTENT_XZ
                || definition.size[1] == 0
                || definition.size[1] > MAX_STRUCTURE_EXTENT_Y
                || definition.size[2] == 0
                || definition.size[2] > MAX_STRUCTURE_EXTENT_XZ
            {
                return Err(AssetsError::Validation {
                    path: target_path.to_owned(),
                    message: format!(
                        "estrutura estatica {} com dimensoes invalidas",
                        structure_index
                    ),
                });
            }
            let voxel_count =
                definition.size[0] as u64 * definition.size[1] as u64 * definition.size[2] as u64;
            let voxel_end = definition.voxel_offset as u64 + voxel_count;
            if voxel_end > decoded.structure_voxels.len() as u64 {
                return Err(AssetsError::Validation {
                    path: target_path.to_owned(),
                    message: format!(
                        "estrutura estatica {} excede limites de structure_voxels",
                        structure_index
                    ),
                });
            }
            for &block_id in
                &decoded.structure_voxels[definition.voxel_offset as usize..voxel_end as usize]
            {
                if block_id >= block_count {
                    return Err(AssetsError::Validation {
                        path: target_path.to_owned(),
                        message: format!(
                            "estrutura estatica {} referencia block_id invalido ({})",
                            structure_index, block_id
                        ),
                    });
                }
            }
        } else if definition.kind == STRUCTURE_KIND_PROCEDURAL {
            if decoded.structure_handlers[structure_index].is_empty() {
                return Err(AssetsError::Validation {
                    path: target_path.to_owned(),
                    message: format!("estrutura procedural {} sem handler", structure_index),
                });
            }
            if definition.size[0] > MAX_STRUCTURE_EXTENT_XZ
                || definition.size[1] > MAX_STRUCTURE_EXTENT_Y
                || definition.size[2] > MAX_STRUCTURE_EXTENT_XZ
            {
                return Err(AssetsError::Validation {
                    path: target_path.to_owned(),
                    message: format!(
                        "estrutura procedural {} excede max_extents",
                        structure_index
                    ),
                });
            }
        }
    }

    for (biome_index, biome) in decoded.biome_definitions.iter().enumerate() {
        if biome.layer_start as u64 + biome.layer_count as u64
            > decoded.biome_noise_layers.len() as u64
        {
            return Err(AssetsError::Validation {
                path: target_path.to_owned(),
                message: format!("bioma {} excede limites de biome_noise_layers", biome_index),
            });
        }
        let first_structure = biome.packed_structures & 0xFFFF;
        let structure_entry_count = (biome.packed_structures >> 16) & 0xFFFF;
        if first_structure as u64 + structure_entry_count as u64
            > decoded.biome_structures.len() as u64
        {
            return Err(AssetsError::Validation {
                path: target_path.to_owned(),
                message: format!("bioma {} excede limites de biome_structures", biome_index),
            });
        }
    }

    for (entry_index, biome_entry) in decoded.biome_structures.iter().enumerate() {
        if biome_entry.structure_index >= decoded.structure_definitions.len() as u32 {
            return Err(AssetsError::Validation {
                path: target_path.to_owned(),
                message: format!(
                    "entrada biome_structures[{}] referencia structure_index invalido",
                    entry_index
                ),
            });
        }
        if biome_entry.min_terrain_y > biome_entry.max_terrain_y {
            return Err(AssetsError::Validation {
                path: target_path.to_owned(),
                message: format!(
                    "entrada biome_structures[{}] possui min_terrain_y > max_terrain_y",
                    entry_index
                ),
            });
        }
        if biome_entry.spawn_chance_per_mille > 1000 {
            return Err(AssetsError::Validation {
                path: target_path.to_owned(),
                message: format!(
                    "entrada biome_structures[{}] possui spawn_chance_per_mille > 1000",
                    entry_index
                ),
            });
        }
    }

    Ok(())
}

pub fn fnv1a_64_tag(tag: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in tag.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3u64);
    }
    hash
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn test_load_real_game_vpack() {
        let pack_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        let assets = VoxelAssets::load(&pack_path).expect("game.vpack deve carregar com sucesso");
        assert!(assets.loaded);
        assert!(!assets.block_is_solid(0));
        assert!(!assets.registry.is_empty());
        assert!(!assets.biomes.biomes.is_empty());
    }

    #[test]
    fn core_pack_has_sound_for_every_block_biome_and_dungeon() {
        use vox_vpack::audio::AudioEventKind;

        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        let assets = VoxelAssets::load(&path).expect("game.vpack");
        let catalog = &assets.audio_catalog;
        for (block, name) in (0u32..).zip(&assets.block_names).skip(1) {
            for kind in [
                AudioEventKind::BlockStep,
                AudioEventKind::BlockBreak,
                AudioEventKind::BlockPlace,
            ] {
                assert!(catalog.resolve(kind.id(), block).is_some(), "{name}");
            }
        }
        for (biome, name) in (0u32..).zip(&assets.biomes.names) {
            if name.starts_with("core:") {
                assert!(
                    catalog.zones.iter().any(|zone| zone.biomes == [biome]),
                    "{name}"
                );
            }
        }
        for name in ["core:masmorra", "core:cripta_do_jardim", "core:labirinto_das_raizes"] {
            let structure = assets
                .structure_names
                .iter()
                .position(|candidate| candidate == name)
                .unwrap_or_else(|| panic!("estrutura {name}")) as u32;
            assert!(
                catalog
                    .zones
                    .iter()
                    .any(|zone| zone.structures.contains(&structure)),
                "{name}"
            );
        }
        assert!(!assets.sound_assets.is_empty());
    }

    #[test]
    fn wind_moves_leaves_and_plants_of_the_core_pack() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        let assets = VoxelAssets::load(&path).expect("game.vpack");
        let moves = |name: &str| {
            let index = assets
                .block_names
                .iter()
                .position(|candidate| candidate == name)
                .unwrap_or_else(|| panic!("bloco {name}"));
            assets.wind_permeable_blocks()[index]
        };
        for name in ["core:oak_leaves", "core:short_grass", "core:poppy", "core:weeping_vines"] {
            assert!(moves(name), "{name}");
        }
        for name in ["core:grama", "core:pedra", "core:chapeu_vermelho", "core:red_mushroom"] {
            assert!(!moves(name), "{name}");
        }
    }

    #[test]
    fn test_real_game_vpack_v10_modding_standard_suite() {
        let pack_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/game.vpack");
        let assets = VoxelAssets::load(&pack_path).expect("game.vpack v10 deve carregar");
        let conditions = crate::world_conditions::WorldConditionCatalog::from_assets(&assets);

        let block_id = |name: &str| {
            assets
                .block_names
                .iter()
                .position(|item| item == name)
                .map(|idx| idx as u32)
                .unwrap_or_else(|| panic!("bloco '{}' ausente no game.vpack", name))
        };

        let sapling_id = block_id("core:oak_sapling");
        let grama_id = block_id("core:grama");
        let pedra_id = block_id("core:pedra");
        let copper_id = block_id("core:copper_block");
        let tnt_id = block_id("core:tnt");
        let bedrock_id = block_id("core:bedrock");
        let tocha_id = block_id("core:tocha");

        assert!(conditions.block_rules(sapling_id).is_some());
        assert_eq!(
            assets.registry[copper_id as usize].flags
                & crate::voxel_types::BLOCK_DEFINITION_FLAG_HAS_ECS_ENTITY,
            0
        );
        assert!(
            conditions
                .block_rules(copper_id)
                .is_some_and(|r| !r.random_tickers.is_empty())
        );
        assert!(
            conditions
                .block_rules(tnt_id)
                .is_some_and(|r| r.explosive.is_some())
        );
        assert!(conditions.blast_resistance(bedrock_id) > 1000.0);

        let soil_hash = vox_mod_abi::fnv1a_64_hash(b"soil");
        let mut block_tags: std::collections::HashMap<u64, Vec<u32>> =
            std::collections::HashMap::new();
        for entry in &assets.block_tags {
            if let Some(id) = assets
                .block_names
                .iter()
                .position(|name| name == &entry.block_name)
                .map(|idx| idx as u32)
            {
                let hash = vox_mod_abi::fnv1a_64_hash(entry.tag_name.as_bytes());
                let list = block_tags.entry(hash).or_default();
                if !list.contains(&id) {
                    list.push(id);
                    list.sort_unstable();
                }
            }
        }
        assert!(
            block_tags
                .get(&soil_hash)
                .is_some_and(|list| list.binary_search(&grama_id).is_ok())
        );

        let mut mirror = crate::voxel_mirror::MirrorManager::new(4, 2);
        let page_idx = mirror.acquire_page([0, 0, 0]).unwrap();
        mirror.pool[page_idx].state = crate::voxel_mirror::MirrorPageState::Materialized;
        mirror.pool[page_idx].solid[5 | (5 << 5)] |= 1u32 << 4;
        mirror.pool[page_idx].ids[4 | (5 << 5) | (5 << 10)] = grama_id as u16;
        assert!(conditions.check_placement(sapling_id, [5, 5, 5], &mirror, &block_tags));
        mirror.pool[page_idx].ids[4 | (5 << 5) | (5 << 10)] = pedra_id as u16;
        assert!(!conditions.check_placement(sapling_id, [5, 5, 5], &mirror, &block_tags));

        let morcego_id = assets
            .mob_species
            .iter()
            .position(|sp| sp.species_name == "core:morcego")
            .expect("core:morcego presente") as u32;
        assert!(
            assets
                .mob_prefabs_by_id
                .get(&morcego_id)
                .is_some_and(|prefs| prefs
                    .iter()
                    .any(|p| p.component_name == vox_mod_abi::COMPONENT_MOB_AERIAL_LOCOMOTION))
        );

        let torch_prefs = assets.block_prefabs(tocha_id);
        assert!(
            torch_prefs
                .iter()
                .any(|p| p.component_name == vox_mod_abi::COMPONENT_FUEL_BURNER)
        );
        assert!(
            torch_prefs
                .iter()
                .any(|p| p.component_name == vox_mod_abi::COMPONENT_LIGHT_ANIMATOR)
        );
        assert!(
            torch_prefs
                .iter()
                .any(|p| p.component_name == vox_mod_abi::COMPONENT_DYNAMIC_VOXEL_LIGHT)
        );
    }
}
