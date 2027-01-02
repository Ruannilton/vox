use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Map, Value};
use vox_vpack::audio::VpackAudio;
use vox_vpack::texture_animation::is_texture_sheet;
use vox_vpack::vmod::{VmodArchive, VmodEntry, VmodEntryKind, has_wasm_magic, vmod_decode};
use vox_vpack::{
    BIOME_DEFAULT_CLIFF_SLOPE_THRESHOLD, BIOME_DEFAULT_DISTORTION,
    BIOME_DEFAULT_HEIGHT_SCALE, BIOME_DEFAULT_LAPSE_RATE, BIOME_DEFAULT_SEA_LEVEL,
    BIOME_DEFAULT_SEED, BIOME_DEFAULT_TEMPERATURE_FREQUENCY, BIOME_DEFAULT_TRANSITION_THRESHOLD,
    BIOME_DEFAULT_HUMIDITY_FREQUENCY, BiomeGlobals, MAX_BLOCK_ID, MAX_FLUID_ID,
    NOISE_GRAPH_INVALID_ID,
};

use crate::audio::register_audio;

pub(crate) const EMPTY_FLUID_NAME: &str = "core:empty";
pub(crate) const WATER_FLUID_NAME: &str = "core:water";
pub(crate) const WATER_FLUID_ID: u32 = 1;
pub(crate) const FLUID_IDMAP_PREFIX: &str = "fluid/";
const BLOCK_COUNT_WARNING: usize = 3000;

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct ModWorldgenConfig {
    pub(crate) pipeline: Option<String>,
    pub(crate) default_biome_generator: Option<String>,
    pub(crate) terrain_graph: Option<String>,
    pub(crate) erosion_graph: Option<String>,
    pub(crate) temperature_graph: Option<String>,
    pub(crate) humidity_graph: Option<String>,
    pub(crate) sea_level: Option<f64>,
    pub(crate) lapse_rate: Option<f64>,
    pub(crate) height_scale: Option<f64>,
    pub(crate) cliff_slope_threshold: Option<f64>,
    pub(crate) seed: Option<i64>,
    pub(crate) distortion_strength: Option<f64>,
    pub(crate) transition_threshold: Option<f64>,
    pub(crate) temperature_frequency: Option<f64>,
    pub(crate) humidity_frequency: Option<f64>,
    pub(crate) world_offset: Option<[f64; 2]>,
    pub(crate) caves: Option<Value>,
    pub(crate) underground_biomes: Option<Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct ModManifestFull {
    #[serde(default)]
    pub(crate) dependencies: Vec<String>,
    #[serde(default)]
    pub(crate) block_order: Vec<String>,
    #[serde(default)]
    pub(crate) worldgen: Option<ModWorldgenConfig>,
}

pub(crate) struct LoadedMod {
    pub(crate) archive: VmodArchive,
    pub(crate) manifest: ModManifestFull,
}

#[derive(Clone)]
pub(crate) struct ResolvedTextureEntry {
    pub(crate) canonical_name: String,
    pub(crate) png_bytes: Vec<u8>,
    pub(crate) content_hash: u64,
}

#[derive(Clone)]
pub(crate) struct ResolvedMeshEntry {
    pub(crate) canonical_name: String,
    pub(crate) is_vmesh: bool,
    pub(crate) raw_bytes: Vec<u8>,
    pub(crate) content_hash: u64,
}

#[derive(Clone)]
pub(crate) struct ResolvedBlockEntry {
    pub(crate) canonical_name: String,
    pub(crate) owner_mod: String,
    pub(crate) fields: Map<String, Value>,
    pub(crate) assigned_id: u32,
}

#[derive(Clone)]
pub(crate) struct ResolvedBiomeEntry {
    pub(crate) canonical_name: String,
    pub(crate) owner_mod: String,
    pub(crate) fields: Map<String, Value>,
}

#[derive(Clone)]
pub(crate) struct ResolvedObjectEntry {
    pub(crate) canonical_name: String,
    pub(crate) owner_mod: String,
    pub(crate) fields: Map<String, Value>,
}

#[derive(Clone)]
pub(crate) struct ResolvedWasmEntry {
    pub(crate) canonical_name: String,
    pub(crate) wasm_bytes: Vec<u8>,
}

#[derive(Clone)]
pub(crate) struct ResolvedEcsWasmEntry {
    pub(crate) mod_id: String,
    pub(crate) module_name: String,
    pub(crate) wasm_bytes: Vec<u8>,
}

#[derive(Clone)]
pub(crate) struct ResolvedWorldgenModuleEntry {
    pub(crate) module_name: String,
    pub(crate) slang_source: String,
}

#[derive(Clone)]
pub(crate) struct ResolvedWorldgenGraphEntry {
    pub(crate) graph_name: String,
    pub(crate) json_source: String,
}

#[derive(Clone)]
pub(crate) struct StringPair {
    pub(crate) key: String,
    pub(crate) value: String,
}

#[derive(Clone)]
pub(crate) struct BinaryEntry {
    pub(crate) name: String,
    pub(crate) data: Vec<u8>,
}

pub(crate) struct ResolvedPack {
    pub(crate) mods: Vec<(String, String)>,
    pub(crate) worldgen: BiomeGlobals,
    pub(crate) worldgen_pipeline: String,
    pub(crate) worldgen_default_biome_generator: String,
    pub(crate) worldgen_terrain_graph: String,
    pub(crate) worldgen_erosion_graph: String,
    pub(crate) worldgen_temperature_graph: String,
    pub(crate) worldgen_humidity_graph: String,
    pub(crate) worldgen_caves: Option<Map<String, Value>>,
    pub(crate) worldgen_underground_biomes: Option<Map<String, Value>>,
    pub(crate) textures: BTreeMap<String, ResolvedTextureEntry>,
    pub(crate) meshes: BTreeMap<String, ResolvedMeshEntry>,
    pub(crate) emitters: BTreeMap<String, ResolvedObjectEntry>,
    pub(crate) fluids: BTreeMap<String, ResolvedObjectEntry>,
    pub(crate) blocks: Vec<ResolvedBlockEntry>,
    pub(crate) block_index: HashMap<String, usize>,
    pub(crate) biomes: Vec<ResolvedBiomeEntry>,
    pub(crate) biome_index: HashMap<String, usize>,
    pub(crate) structures: Vec<ResolvedObjectEntry>,
    pub(crate) structure_index: HashMap<String, usize>,
    pub(crate) vegetation: Vec<ResolvedObjectEntry>,
    pub(crate) vegetation_index: HashMap<String, usize>,
    pub(crate) ores: Vec<ResolvedObjectEntry>,
    pub(crate) ore_index: HashMap<String, usize>,
    pub(crate) particles: Vec<ResolvedObjectEntry>,
    pub(crate) particle_index: HashMap<String, usize>,
    pub(crate) audio: VpackAudio,
    pub(crate) wasm_modules: Vec<ResolvedWasmEntry>,
    pub(crate) wasm_index: HashMap<String, usize>,
    pub(crate) ecs_wasm_modules: Vec<ResolvedEcsWasmEntry>,
    pub(crate) ecs_component_schemas: Vec<StringPair>,
    pub(crate) ecs_component_schema_index: HashMap<String, usize>,
    pub(crate) worldgen_modules: Vec<ResolvedWorldgenModuleEntry>,
    pub(crate) worldgen_module_index: HashMap<String, usize>,
    pub(crate) worldgen_graphs: Vec<ResolvedWorldgenGraphEntry>,
    pub(crate) worldgen_graph_index: HashMap<String, usize>,
    pub(crate) mob_species: Vec<StringPair>,
    pub(crate) mob_species_index: HashMap<String, usize>,
    pub(crate) mob_rigs: Vec<StringPair>,
    pub(crate) mob_rig_index: HashMap<String, usize>,
    pub(crate) blockbench_models: Vec<StringPair>,
    pub(crate) blockbench_model_index: HashMap<String, usize>,
    pub(crate) block_tags: Vec<StringPair>,
    pub(crate) mob_tags: Vec<StringPair>,
    pub(crate) structure_tags: Vec<StringPair>,
    pub(crate) block_rules: Vec<StringPair>,
    pub(crate) world_tickers: Vec<StringPair>,
    pub(crate) ui_screens: Vec<StringPair>,
    pub(crate) ui_styles: Vec<StringPair>,
    pub(crate) ui_patches: Vec<StringPair>,
    pub(crate) ui_textures: Vec<BinaryEntry>,
    pub(crate) ui_fonts: Vec<BinaryEntry>,
    pub(crate) block_id_order: Vec<i32>,
    pub(crate) absent_block_ids: BTreeMap<u32, String>,
    pub(crate) fluid_id_order: Vec<String>,
    pub(crate) absent_fluid_ids: BTreeMap<u32, String>,
}

pub(crate) fn canonicalize_resource_id(mod_id: &str, name: &str) -> String {
    if name.contains(':') {
        name.to_string()
    } else {
        format!("{mod_id}:{name}")
    }
}

pub(crate) fn is_underground_biome(fields: &Map<String, Value>) -> bool {
    fields
        .get("underground")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

pub(crate) fn load_all_vmods(vmod_paths: &[String]) -> Result<Vec<LoadedMod>, String> {
    let mut loaded = Vec::with_capacity(vmod_paths.len());
    let mut seen_ids: HashMap<String, String> = HashMap::new();

    for path in vmod_paths {
        let file_bytes =
            fs::read(path).map_err(|error| format!("não foi possível ler '{path}': {error}"))?;
        let archive = vmod_decode(&file_bytes).map_err(|error| format!("{path}: {error}"))?;
        if let Some(previous_path) = seen_ids.get(&archive.mod_id) {
            return Err(format!(
                "mod '{}' carregado em duplicidade ('{previous_path}' e '{path}')",
                archive.mod_id
            ));
        }
        seen_ids.insert(archive.mod_id.clone(), path.clone());

        let manifest_entry = archive
            .entries
            .iter()
            .find(|entry| entry.kind == VmodEntryKind::Manifest)
            .ok_or_else(|| format!("{path}: mod.json ausente no arquivo .vmod"))?;
        let manifest: ModManifestFull = serde_json::from_slice(&manifest_entry.data)
            .map_err(|error| format!("{path}: mod.json inválido: {error}"))?;

        loaded.push(LoadedMod { archive, manifest });
    }

    for mod_entry in &loaded {
        for dependency in &mod_entry.manifest.dependencies {
            if !seen_ids.contains_key(dependency) {
                return Err(format!(
                    "mod '{}' depende de '{dependency}', que não foi fornecido na lista de mods",
                    mod_entry.archive.mod_id
                ));
            }
        }
    }

    Ok(loaded)
}

pub(crate) fn resolve_mods(
    loaded_mods: &[LoadedMod],
    previous_idmap_path: Option<&Path>,
) -> Result<ResolvedPack, String> {
    let mut resolved = ResolvedPack {
        mods: Vec::with_capacity(loaded_mods.len()),
        worldgen: BiomeGlobals {
            semente: BIOME_DEFAULT_SEED,
            forca_distorcao: BIOME_DEFAULT_DISTORTION,
            limiar_transicao: BIOME_DEFAULT_TRANSITION_THRESHOLD,
            frequencia_temperatura: BIOME_DEFAULT_TEMPERATURE_FREQUENCY,
            frequencia_umidade: BIOME_DEFAULT_HUMIDITY_FREQUENCY,
            terrain_graph_id: NOISE_GRAPH_INVALID_ID,
            erosion_graph_id: NOISE_GRAPH_INVALID_ID,
            temperature_graph_id: NOISE_GRAPH_INVALID_ID,
            humidity_graph_id: NOISE_GRAPH_INVALID_ID,
            sea_level: BIOME_DEFAULT_SEA_LEVEL,
            lapse_rate: BIOME_DEFAULT_LAPSE_RATE,
            height_scale: BIOME_DEFAULT_HEIGHT_SCALE,
            cliff_slope_threshold: BIOME_DEFAULT_CLIFF_SLOPE_THRESHOLD,
            ..BiomeGlobals::default()
        },
        worldgen_pipeline: String::new(),
        worldgen_default_biome_generator: String::new(),
        worldgen_terrain_graph: String::new(),
        worldgen_erosion_graph: String::new(),
        worldgen_temperature_graph: String::new(),
        worldgen_humidity_graph: String::new(),
        worldgen_caves: None,
        worldgen_underground_biomes: None,
        textures: BTreeMap::new(),
        meshes: BTreeMap::new(),
        emitters: BTreeMap::new(),
        fluids: BTreeMap::new(),
        blocks: Vec::new(),
        block_index: HashMap::new(),
        biomes: Vec::new(),
        biome_index: HashMap::new(),
        structures: Vec::new(),
        structure_index: HashMap::new(),
        vegetation: Vec::new(),
        vegetation_index: HashMap::new(),
        ores: Vec::new(),
        ore_index: HashMap::new(),
        particles: Vec::new(),
        particle_index: HashMap::new(),
        audio: VpackAudio::default(),
        wasm_modules: Vec::new(),
        wasm_index: HashMap::new(),
        ecs_wasm_modules: Vec::new(),
        ecs_component_schemas: Vec::new(),
        ecs_component_schema_index: HashMap::new(),
        worldgen_modules: Vec::new(),
        worldgen_module_index: HashMap::new(),
        worldgen_graphs: Vec::new(),
        worldgen_graph_index: HashMap::new(),
        mob_species: Vec::new(),
        mob_species_index: HashMap::new(),
        mob_rigs: Vec::new(),
        mob_rig_index: HashMap::new(),
        blockbench_models: Vec::new(),
        blockbench_model_index: HashMap::new(),
        block_tags: Vec::new(),
        mob_tags: Vec::new(),
        structure_tags: Vec::new(),
        block_rules: Vec::new(),
        world_tickers: Vec::new(),
        ui_screens: Vec::new(),
        ui_styles: Vec::new(),
        ui_patches: Vec::new(),
        ui_textures: Vec::new(),
        ui_fonts: Vec::new(),
        block_id_order: Vec::new(),
        absent_block_ids: BTreeMap::new(),
        fluid_id_order: Vec::new(),
        absent_fluid_ids: BTreeMap::new(),
    };

    for mod_entry in loaded_mods {
        let mod_id = &mod_entry.archive.mod_id;
        resolved
            .mods
            .push((mod_id.clone(), mod_entry.archive.mod_version.clone()));
        apply_worldgen_config(&mut resolved, mod_entry.manifest.worldgen.as_ref(), mod_id)?;

        for entry in &mod_entry.archive.entries {
            match entry.kind {
                VmodEntryKind::TexturePng => register_texture(&mut resolved, mod_id, entry),
                VmodEntryKind::MeshVmesh => register_vmesh(&mut resolved, mod_id, entry),
                VmodEntryKind::MeshJson => register_json_mesh(&mut resolved, mod_id, entry)?,
                VmodEntryKind::EmitterJson => register_emitters(&mut resolved, mod_id, entry)?,
                VmodEntryKind::FluidJson => register_fluid(&mut resolved, mod_id, entry)?,
                VmodEntryKind::WasmModule => register_wasm_module(&mut resolved, mod_id, entry)?,
                VmodEntryKind::EcsWasmModule => {
                    register_ecs_wasm_module(&mut resolved, mod_id, entry)
                }
                VmodEntryKind::EcsComponentJson => {
                    register_string_pair_entry(
                        &mut resolved.ecs_component_schemas,
                        &mut resolved.ecs_component_schema_index,
                        mod_id,
                        &entry.path,
                        "ecs/components/",
                        ".component.json",
                        &entry.data,
                    );
                }
                VmodEntryKind::WorldgenSlang => {
                    register_worldgen_module(&mut resolved, mod_id, entry)
                }
                VmodEntryKind::WorldgenGraph => {
                    register_worldgen_graph(&mut resolved, mod_id, entry)
                }
                VmodEntryKind::MobJson => {
                    let qualified_bytes = qualify_mob_particles(mod_id, &entry.data);
                    register_string_pair_entry(
                        &mut resolved.mob_species,
                        &mut resolved.mob_species_index,
                        mod_id,
                        &entry.path,
                        "mobs/",
                        ".json",
                        &qualified_bytes,
                    );
                }
                VmodEntryKind::MobRigJson => {
                    register_string_pair_entry(
                        &mut resolved.mob_rigs,
                        &mut resolved.mob_rig_index,
                        mod_id,
                        &entry.path,
                        "mobs/rigs/",
                        ".rig.json",
                        &entry.data,
                    );
                }
                VmodEntryKind::BlockbenchModel => {
                    register_blockbench_model_entry(
                        &mut resolved.blockbench_models,
                        &mut resolved.blockbench_model_index,
                        mod_id,
                        &entry.path,
                        &entry.data,
                    );
                }
                _ => {}
            }
        }
    }

    for mod_entry in loaded_mods {
        let mod_id = &mod_entry.archive.mod_id;
        for entry in &mod_entry.archive.entries {
            match entry.kind {
                VmodEntryKind::BlockJson => register_blocks(&mut resolved, mod_id, entry)?,
                VmodEntryKind::BiomeJson => register_biomes(&mut resolved, mod_id, entry)?,
                VmodEntryKind::StructureJson => register_structures(&mut resolved, mod_id, entry)?,
                VmodEntryKind::VegetationJson => register_vegetation(&mut resolved, mod_id, entry)?,
                VmodEntryKind::OreJson => register_ore(&mut resolved, mod_id, entry)?,
                VmodEntryKind::ParticleJson => register_particle(&mut resolved, mod_id, entry)?,
                VmodEntryKind::SoundJson
                | VmodEntryKind::AcousticMaterialJson
                | VmodEntryKind::SoundPatchJson
                | VmodEntryKind::AudioZoneJson
                | VmodEntryKind::SoundAssetOgg => {
                    register_audio(&mut resolved.audio, mod_id, entry)?;
                }
                VmodEntryKind::UiScreenJson => {
                    resolved.ui_screens.push(StringPair {
                        key: format!("{mod_id}:{}", entry.path),
                        value: String::from_utf8_lossy(&entry.data).into_owned(),
                    });
                }
                VmodEntryKind::UiStyleJson => {
                    resolved.ui_styles.push(StringPair {
                        key: format!("{mod_id}:{}", entry.path),
                        value: String::from_utf8_lossy(&entry.data).into_owned(),
                    });
                }
                VmodEntryKind::UiPatchJson => {
                    resolved.ui_patches.push(StringPair {
                        key: format!("{mod_id}:{}", entry.path),
                        value: String::from_utf8_lossy(&entry.data).into_owned(),
                    });
                }
                VmodEntryKind::UiTexturePng => {
                    resolved.ui_textures.push(BinaryEntry {
                        name: format!("{mod_id}:{}", entry.path),
                        data: entry.data.clone(),
                    });
                }
                VmodEntryKind::UiFont => {
                    resolved.ui_fonts.push(BinaryEntry {
                        name: format!("{mod_id}:{}", entry.path),
                        data: entry.data.clone(),
                    });
                }
                _ => {}
            }
        }
        for entry in &mod_entry.archive.entries {
            if entry.kind == VmodEntryKind::OverrideJson {
                apply_override(&mut resolved, mod_id, entry)?;
            }
        }
    }

    move_underground_biomes_to_end(&mut resolved);

    let previous_ids = read_previous_ids(previous_idmap_path)?;
    assign_block_ids(&mut resolved, loaded_mods, &previous_ids)?;
    assign_fluid_ids(&mut resolved, &previous_ids)?;
    Ok(resolved)
}

fn move_underground_biomes_to_end(resolved: &mut ResolvedPack) {
    let mut ordered = Vec::with_capacity(resolved.biomes.len());
    for wants_underground in [false, true] {
        for entry in &resolved.biomes {
            if is_underground_biome(&entry.fields) == wants_underground {
                resolved
                    .biome_index
                    .insert(entry.canonical_name.clone(), ordered.len());
                ordered.push(entry.clone());
            }
        }
    }
    resolved.biomes = ordered;
}

fn apply_worldgen_config(
    resolved: &mut ResolvedPack,
    config_option: Option<&ModWorldgenConfig>,
    mod_id: &str,
) -> Result<(), String> {
    let Some(cfg) = config_option else {
        return Ok(());
    };
    let globals = &mut resolved.worldgen;
    if let Some(ref value) = cfg.pipeline {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            resolved.worldgen_pipeline = trimmed.to_string();
        }
    }
    if let Some(ref value) = cfg.default_biome_generator {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            resolved.worldgen_default_biome_generator = trimmed.to_string();
        }
    }
    if let Some(ref value) = cfg.terrain_graph {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            resolved.worldgen_terrain_graph = canonicalize_resource_id(mod_id, trimmed);
        }
    }
    if let Some(ref value) = cfg.erosion_graph {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            resolved.worldgen_erosion_graph = canonicalize_resource_id(mod_id, trimmed);
        }
    }
    if let Some(ref value) = cfg.temperature_graph {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            resolved.worldgen_temperature_graph = canonicalize_resource_id(mod_id, trimmed);
        }
    }
    if let Some(ref value) = cfg.humidity_graph {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            resolved.worldgen_humidity_graph = canonicalize_resource_id(mod_id, trimmed);
        }
    }
    if let Some(value) = cfg.sea_level {
        globals.sea_level = value as f32;
    }
    if let Some(value) = cfg.lapse_rate {
        globals.lapse_rate = value as f32;
    }
    if let Some(value) = cfg.height_scale {
        let cast = value as f32;
        if cast <= 0.0 {
            return Err(format!("mod '{mod_id}': worldgen.height_scale deve ser > 0"));
        }
        globals.height_scale = cast;
    }
    if let Some(value) = cfg.cliff_slope_threshold {
        let cast = value as f32;
        if cast <= 0.0 {
            return Err(format!(
                "mod '{mod_id}': worldgen.cliff_slope_threshold deve ser > 0"
            ));
        }
        globals.cliff_slope_threshold = cast;
    }
    if let Some(seed) = cfg.seed {
        if seed < 0 || seed > i64::from(u32::MAX) {
            return Err(format!("mod '{mod_id}': worldgen.seed fora de 0..u32"));
        }
        globals.semente = seed as u32;
    }
    if let Some(value) = cfg.distortion_strength {
        let cast = value as f32;
        if cast < 0.0 {
            return Err(format!(
                "mod '{mod_id}': worldgen.distortion_strength deve ser >= 0"
            ));
        }
        globals.forca_distorcao = cast;
    }
    if let Some(value) = cfg.transition_threshold {
        let cast = value as f32;
        if cast <= 0.0 {
            return Err(format!(
                "mod '{mod_id}': worldgen.transition_threshold deve ser > 0"
            ));
        }
        globals.limiar_transicao = cast;
    }
    if let Some(value) = cfg.temperature_frequency {
        let cast = value as f32;
        if cast <= 0.0 {
            return Err(format!(
                "mod '{mod_id}': worldgen.temperature_frequency deve ser > 0"
            ));
        }
        globals.frequencia_temperatura = cast;
    }
    if let Some(value) = cfg.humidity_frequency {
        let cast = value as f32;
        if cast <= 0.0 {
            return Err(format!(
                "mod '{mod_id}': worldgen.humidity_frequency deve ser > 0"
            ));
        }
        globals.frequencia_umidade = cast;
    }
    if let Some(offset) = cfg.world_offset {
        globals.offset_mundial = [offset[0] as f32, offset[1] as f32];
    }
    if let Some(ref caves_value) = cfg.caves {
        let caves_object = caves_value
            .as_object()
            .ok_or_else(|| format!("mod '{mod_id}': worldgen.caves deve ser um objeto JSON"))?;
        let mut qualified = caves_object.clone();
        if let Some(graph_name) = qualified
            .get("cave_graph")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            qualified.insert(
                "cave_graph".to_string(),
                Value::String(canonicalize_resource_id(mod_id, graph_name)),
            );
        }
        resolved.worldgen_caves = Some(match resolved.worldgen_caves.take() {
            Some(existing) => merge_json_objects(&existing, &qualified),
            None => qualified,
        });
    }
    if let Some(ref underground_value) = cfg.underground_biomes {
        let underground_object = underground_value.as_object().ok_or_else(|| {
            format!("mod '{mod_id}': worldgen.underground_biomes deve ser um objeto JSON")
        })?;
        let mut qualified = underground_object.clone();
        if let Some(climate_object) = qualified.get_mut("climate").and_then(Value::as_object_mut) {
            for graph_key in ["temperature_graph", "humidity_graph", "weirdness_graph"] {
                if let Some(graph_name) = climate_object
                    .get(graph_key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                {
                    climate_object.insert(
                        graph_key.to_string(),
                        Value::String(canonicalize_resource_id(mod_id, graph_name)),
                    );
                }
            }
        }
        resolved.worldgen_underground_biomes =
            Some(match resolved.worldgen_underground_biomes.take() {
                Some(existing) => merge_json_objects(&existing, &qualified),
                None => qualified,
            });
    }
    Ok(())
}

fn register_texture(resolved: &mut ResolvedPack, mod_id: &str, entry: &VmodEntry) {
    let relative = entry.path.strip_prefix("textures/").unwrap_or(&entry.path);
    let short_name = relative.strip_suffix(".png").unwrap_or(relative);
    let canonical_short = canonicalize_resource_id(mod_id, short_name);
    let canonical_full = canonicalize_resource_id(mod_id, &entry.path);
    let record = ResolvedTextureEntry {
        canonical_name: canonical_short.clone(),
        png_bytes: entry.data.clone(),
        content_hash: entry.content_hash,
    };
    resolved.textures.insert(canonical_short, record.clone());
    resolved.textures.insert(canonical_full, record);
}

fn register_vmesh(resolved: &mut ResolvedPack, mod_id: &str, entry: &VmodEntry) {
    let relative = entry.path.strip_prefix("meshes/").unwrap_or(&entry.path);
    let short_name = relative.strip_suffix(".vmesh").unwrap_or(relative);
    let canonical_short = canonicalize_resource_id(mod_id, short_name);
    let canonical_path = canonicalize_resource_id(mod_id, &entry.path);
    let record = ResolvedMeshEntry {
        canonical_name: canonical_path.clone(),
        is_vmesh: true,
        raw_bytes: entry.data.clone(),
        content_hash: entry.content_hash,
    };
    resolved.meshes.insert(canonical_short, record.clone());
    resolved.meshes.insert(canonical_path, record);
}

fn register_wasm_module(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    if !has_wasm_magic(&entry.data) {
        return Err(format!(
            "{mod_id}:{}: módulo .wasm inválido (magic \\0asm ausente)",
            entry.path
        ));
    }
    let relative = entry
        .path
        .strip_prefix("scripts/")
        .or_else(|| entry.path.strip_prefix("wasm/"))
        .unwrap_or(&entry.path);
    let short_name = relative.strip_suffix(".wasm").unwrap_or(relative);
    let canonical_name = canonicalize_resource_id(mod_id, short_name);
    let record = ResolvedWasmEntry {
        canonical_name: canonical_name.clone(),
        wasm_bytes: entry.data.clone(),
    };
    if let Some(&existing_index) = resolved.wasm_index.get(&canonical_name) {
        resolved.wasm_modules[existing_index] = record;
    } else {
        let new_index = resolved.wasm_modules.len();
        resolved.wasm_modules.push(record);
        resolved.wasm_index.insert(canonical_name, new_index);
    }
    Ok(())
}

fn register_ecs_wasm_module(resolved: &mut ResolvedPack, mod_id: &str, entry: &VmodEntry) {
    let relative = entry.path.strip_prefix("ecs/").unwrap_or(&entry.path);
    let stem = relative.strip_suffix(".wasm").unwrap_or(relative);
    resolved.ecs_wasm_modules.push(ResolvedEcsWasmEntry {
        mod_id: mod_id.to_string(),
        module_name: stem.to_string(),
        wasm_bytes: entry.data.clone(),
    });
}

fn register_string_pair_entry(
    list: &mut Vec<StringPair>,
    index_map: &mut HashMap<String, usize>,
    mod_id: &str,
    entry_path: &str,
    prefix: &str,
    suffix: &str,
    data: &[u8],
) {
    let relative = entry_path.strip_prefix(prefix).unwrap_or(entry_path);
    let stem = relative.strip_suffix(suffix).unwrap_or(relative);
    let qualified = canonicalize_resource_id(mod_id, stem);
    let pair = StringPair {
        key: qualified.clone(),
        value: String::from_utf8_lossy(data).into_owned(),
    };
    if let Some(&existing_index) = index_map.get(&qualified) {
        list[existing_index] = pair;
    } else {
        index_map.insert(qualified, list.len());
        list.push(pair);
    }
}

fn register_blockbench_model_entry(
    list: &mut Vec<StringPair>,
    index_map: &mut HashMap<String, usize>,
    mod_id: &str,
    entry_path: &str,
    data: &[u8],
) {
    let relative = entry_path
        .strip_prefix("mobs/models/")
        .or_else(|| entry_path.strip_prefix("models/"))
        .unwrap_or(entry_path);
    let stem = relative.strip_suffix(".bbmodel").unwrap_or(relative);
    let qualified = canonicalize_resource_id(mod_id, stem);
    let pair = StringPair {
        key: qualified.clone(),
        value: String::from_utf8_lossy(data).into_owned(),
    };
    if let Some(&existing_index) = index_map.get(&qualified) {
        list[existing_index] = pair;
    } else {
        index_map.insert(qualified, list.len());
        list.push(pair);
    }
}

fn register_worldgen_module(resolved: &mut ResolvedPack, mod_id: &str, entry: &VmodEntry) {
    let relative = entry.path.strip_prefix("worldgen/").unwrap_or(&entry.path);
    let stem = relative.strip_suffix(".slang").unwrap_or(relative);
    let raw_name = format!("mod_{mod_id}_{stem}");
    let module_name: String = raw_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let record = ResolvedWorldgenModuleEntry {
        module_name: module_name.clone(),
        slang_source: String::from_utf8_lossy(&entry.data).into_owned(),
    };
    if let Some(&existing_index) = resolved.worldgen_module_index.get(&module_name) {
        resolved.worldgen_modules[existing_index] = record;
    } else {
        let new_index = resolved.worldgen_modules.len();
        resolved.worldgen_modules.push(record);
        resolved
            .worldgen_module_index
            .insert(module_name, new_index);
    }
}

fn register_worldgen_graph(resolved: &mut ResolvedPack, mod_id: &str, entry: &VmodEntry) {
    let relative = entry
        .path
        .strip_prefix("worldgen/graphs/")
        .unwrap_or(&entry.path);
    let stem = relative.strip_suffix(".vgraph.json").unwrap_or(relative);
    let graph_name = canonicalize_resource_id(mod_id, stem);
    let record = ResolvedWorldgenGraphEntry {
        graph_name: graph_name.clone(),
        json_source: String::from_utf8_lossy(&entry.data).into_owned(),
    };
    if let Some(&existing_index) = resolved.worldgen_graph_index.get(&graph_name) {
        resolved.worldgen_graphs[existing_index] = record;
    } else {
        let new_index = resolved.worldgen_graphs.len();
        resolved.worldgen_graphs.push(record);
        resolved.worldgen_graph_index.insert(graph_name, new_index);
    }
}

fn register_json_mesh(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|_| format!("{mod_id}:{}: JSON inválido", entry.path))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| format!("{mod_id}:{}: malha JSON deve ser um objeto", entry.path))?;
    let mesh_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            let relative = entry.path.strip_prefix("meshes/").unwrap_or(&entry.path);
            relative.strip_suffix(".json").unwrap_or(relative)
        });
    let canonical = canonicalize_resource_id(mod_id, mesh_name);
    let canonical_path = canonicalize_resource_id(mod_id, &entry.path);
    let record = ResolvedMeshEntry {
        canonical_name: canonical.clone(),
        is_vmesh: false,
        raw_bytes: entry.data.clone(),
        content_hash: entry.content_hash,
    };
    resolved.meshes.insert(canonical, record.clone());
    resolved.meshes.insert(canonical_path, record);
    Ok(())
}

fn register_emitters(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|_| format!("{mod_id}:{}: JSON inválido", entry.path))?;
    match parsed {
        Value::Object(object) => {
            if let Some(list_value) = object.get("emitters") {
                let array = list_value.as_array().ok_or_else(|| {
                    format!("{mod_id}:{}: 'emitters' deve ser um array", entry.path)
                })?;
                for item in array {
                    let item_object = item.as_object().ok_or_else(|| {
                        format!(
                            "{mod_id}:{}: item de 'emitters' deve ser objeto",
                            entry.path
                        )
                    })?;
                    register_single_emitter(resolved, mod_id, &entry.path, item_object)?;
                }
                return Ok(());
            }
            register_single_emitter(resolved, mod_id, &entry.path, &object)
        }
        Value::Array(array) => {
            for item in &array {
                let item_object = item.as_object().ok_or_else(|| {
                    format!("{mod_id}:{}: item de emissor deve ser objeto", entry.path)
                })?;
                register_single_emitter(resolved, mod_id, &entry.path, item_object)?;
            }
            Ok(())
        }
        _ => Err(format!(
            "{mod_id}:{}: emissor deve ser objeto ou array",
            entry.path
        )),
    }
}

fn register_single_emitter(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry_path: &str,
    object: &Map<String, Value>,
) -> Result<(), String> {
    let emitter_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{mod_id}:{entry_path}: emissor sem campo 'name'"))?;
    let canonical = canonicalize_resource_id(mod_id, emitter_name);
    if let Some(existing) = resolved.emitters.get(&canonical) {
        return Err(format!(
            "colisão de emissor '{canonical}': já definido por '{}' (e redeclarado por '{mod_id}')",
            existing.owner_mod
        ));
    }
    resolved.emitters.insert(
        canonical.clone(),
        ResolvedObjectEntry {
            canonical_name: canonical,
            owner_mod: mod_id.to_string(),
            fields: object.clone(),
        },
    );
    Ok(())
}

fn register_fluid(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|error| format!("fluido '{}': JSON inválido: {error}", entry.path))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| format!("fluido '{}': raiz deve ser um objeto JSON", entry.path))?;
    let name_str = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("fluido '{}': campo 'name' obrigatório", entry.path))?;
    let canonical = format!("{mod_id}:{name_str}");
    resolved.fluids.insert(
        canonical.clone(),
        ResolvedObjectEntry {
            canonical_name: canonical,
            owner_mod: mod_id.to_string(),
            fields: object.clone(),
        },
    );
    Ok(())
}

fn register_blocks(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|_| format!("{mod_id}:{}: JSON inválido", entry.path))?;
    match parsed {
        Value::Object(object) => {
            if let Some(list_value) = object.get("blocks") {
                let array = list_value.as_array().ok_or_else(|| {
                    format!("{mod_id}:{}: 'blocks' deve ser array", entry.path)
                })?;
                for item in array {
                    let item_object = item.as_object().ok_or_else(|| {
                        format!("{mod_id}:{}: item em 'blocks' deve ser objeto", entry.path)
                    })?;
                    register_single_block(resolved, mod_id, &entry.path, item_object)?;
                }
                return Ok(());
            }
            register_single_block(resolved, mod_id, &entry.path, &object)
        }
        Value::Array(array) => {
            for item in &array {
                let item_object = item.as_object().ok_or_else(|| {
                    format!("{mod_id}:{}: item de bloco deve ser objeto", entry.path)
                })?;
                register_single_block(resolved, mod_id, &entry.path, item_object)?;
            }
            Ok(())
        }
        _ => Err(format!(
            "{mod_id}:{}: bloco deve ser objeto ou array",
            entry.path
        )),
    }
}

fn register_single_block(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry_path: &str,
    object: &Map<String, Value>,
) -> Result<(), String> {
    if object.contains_key("id") {
        return Err(format!(
            "{mod_id}:{entry_path}: campo manual 'id' não é permitido no formato .vmod (IDs são atribuídos automaticamente no .vpack)"
        ));
    }
    let block_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{mod_id}:{entry_path}: bloco sem campo 'name'"))?;
    if block_name.contains(':') {
        return Err(format!(
            "{mod_id}:{entry_path}: nome de bloco '{block_name}' não deve conter ':' (use pasta overrides/ para modificar outro mod)"
        ));
    }
    let canonical = canonicalize_resource_id(mod_id, block_name);
    if canonical == "core:air" {
        return Err(format!(
            "{mod_id}:{entry_path}: 'core:air' é reservado para o slot 0"
        ));
    }
    if let Some(&existing_index) = resolved.block_index.get(&canonical) {
        let existing = &resolved.blocks[existing_index];
        return Err(format!(
            "colisão acidental de bloco '{canonical}': definido por '{}' e novamente por '{mod_id}' (use override explícito em overrides/)",
            existing.owner_mod
        ));
    }
    let normalized = qualify_block_object(mod_id, object);
    let index = resolved.blocks.len();
    resolved.blocks.push(ResolvedBlockEntry {
        canonical_name: canonical.clone(),
        owner_mod: mod_id.to_string(),
        fields: normalized,
        assigned_id: 0,
    });
    resolved.block_index.insert(canonical, index);
    Ok(())
}

fn register_biomes(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|_| format!("{mod_id}:{}: JSON inválido", entry.path))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| format!("{mod_id}:{}: bioma deve ser objeto JSON", entry.path))?;
    let biome_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{mod_id}:{}: bioma sem campo 'name'", entry.path))?;
    let canonical = canonicalize_resource_id(mod_id, biome_name);
    if let Some(&existing_index) = resolved.biome_index.get(&canonical) {
        let existing = &resolved.biomes[existing_index];
        return Err(format!(
            "colisão acidental de bioma '{canonical}': definido por '{}' e novamente por '{mod_id}' (use override explícito)",
            existing.owner_mod
        ));
    }
    let normalized = qualify_biome_object(mod_id, object);
    let index = resolved.biomes.len();
    resolved.biomes.push(ResolvedBiomeEntry {
        canonical_name: canonical.clone(),
        owner_mod: mod_id.to_string(),
        fields: normalized,
    });
    resolved.biome_index.insert(canonical, index);
    Ok(())
}

fn register_structures(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|_| format!("{mod_id}:{}: JSON inválido", entry.path))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| format!("{mod_id}:{}: estrutura deve ser objeto JSON", entry.path))?;
    let structure_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{mod_id}:{}: estrutura sem campo 'name'", entry.path))?;
    if structure_name.contains(':') {
        return Err(format!(
            "{mod_id}:{}: nome de estrutura '{structure_name}' não deve conter ':' (use pasta overrides/ para modificar outro mod)",
            entry.path
        ));
    }
    let canonical = canonicalize_resource_id(mod_id, structure_name);
    if let Some(&existing_index) = resolved.structure_index.get(&canonical) {
        let existing = &resolved.structures[existing_index];
        return Err(format!(
            "colisão acidental de estrutura '{canonical}': definida por '{}' e novamente por '{mod_id}' (use override explícito em overrides/)",
            existing.owner_mod
        ));
    }
    let normalized = qualify_structure_object(mod_id, object, None);
    let index = resolved.structures.len();
    resolved.structures.push(ResolvedObjectEntry {
        canonical_name: canonical.clone(),
        owner_mod: mod_id.to_string(),
        fields: normalized,
    });
    resolved.structure_index.insert(canonical, index);
    Ok(())
}

fn register_particle(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|_| format!("{mod_id}:{}: JSON inválido", entry.path))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| format!("{mod_id}:{}: partícula deve ser objeto JSON", entry.path))?;
    let stem = entry
        .path
        .strip_prefix("particles/")
        .unwrap_or(&entry.path)
        .strip_suffix(".json")
        .unwrap_or(&entry.path);
    let canonical = canonicalize_resource_id(mod_id, stem);
    if let Some(&existing_index) = resolved.particle_index.get(&canonical) {
        return Err(format!(
            "colisão de partícula '{canonical}': definida por '{}' e novamente por '{mod_id}'",
            resolved.particles[existing_index].owner_mod
        ));
    }
    let mut fields = object.clone();
    if let Some(texture_name) = object
        .get("texture")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        fields.insert(
            "texture".to_string(),
            Value::String(canonicalize_resource_id(mod_id, texture_name)),
        );
    }
    resolved
        .particle_index
        .insert(canonical.clone(), resolved.particles.len());
    resolved.particles.push(ResolvedObjectEntry {
        canonical_name: canonical,
        owner_mod: mod_id.to_string(),
        fields,
    });
    Ok(())
}

fn qualify_particle_emitters(mod_id: &str, value: &Value) -> Value {
    let Some(emitters) = value.as_array() else {
        return value.clone();
    };
    let result: Vec<Value> = emitters
        .iter()
        .map(|emitter_value| {
            let Some(emitter) = emitter_value.as_object() else {
                return emitter_value.clone();
            };
            let mut qualified = emitter.clone();
            if let Some(effect_name) = emitter
                .get("effect")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                qualified.insert(
                    "effect".to_string(),
                    Value::String(canonicalize_resource_id(mod_id, effect_name)),
                );
            }
            Value::Object(qualified)
        })
        .collect();
    Value::Array(result)
}

fn qualify_mob_particles(mod_id: &str, data: &[u8]) -> Vec<u8> {
    let Ok(Value::Object(mut object)) = serde_json::from_slice::<Value>(data) else {
        return data.to_vec();
    };
    if let Some(particles_value) = object.get("particles").cloned() {
        object.insert(
            "particles".to_string(),
            qualify_particle_emitters(mod_id, &particles_value),
        );
        if let Ok(encoded) = serde_json::to_vec(&Value::Object(object)) {
            return encoded;
        }
    }
    data.to_vec()
}

fn register_vegetation(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|_| format!("{mod_id}:{}: JSON inválido", entry.path))?;
    let object = parsed.as_object().ok_or_else(|| {
        format!(
            "{mod_id}:{}: espécie de vegetação deve ser objeto JSON",
            entry.path
        )
    })?;
    let species_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            format!(
                "{mod_id}:{}: espécie de vegetação sem campo 'name'",
                entry.path
            )
        })?;
    if species_name.contains(':') {
        return Err(format!(
            "{mod_id}:{}: nome de espécie '{species_name}' não deve conter ':' (use pasta overrides/ para modificar outro mod)",
            entry.path
        ));
    }
    let canonical = canonicalize_resource_id(mod_id, species_name);
    if let Some(&existing_index) = resolved.vegetation_index.get(&canonical) {
        return Err(format!(
            "colisão acidental de espécie de vegetação '{canonical}': definida por '{}' e novamente por '{mod_id}' (use override explícito em overrides/)",
            resolved.vegetation[existing_index].owner_mod
        ));
    }
    let index = resolved.vegetation.len();
    resolved.vegetation.push(ResolvedObjectEntry {
        canonical_name: canonical.clone(),
        owner_mod: mod_id.to_string(),
        fields: qualify_vegetation_object(mod_id, object),
    });
    resolved.vegetation_index.insert(canonical, index);
    Ok(())
}

fn register_ore(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|_| format!("{mod_id}:{}: JSON inválido", entry.path))?;
    let object = parsed.as_object().ok_or_else(|| {
        format!(
            "{mod_id}:{}: regra de minério deve ser objeto JSON",
            entry.path
        )
    })?;
    let ore_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            format!(
                "{mod_id}:{}: regra de minério sem campo 'name'",
                entry.path
            )
        })?;
    if ore_name.contains(':') {
        return Err(format!(
            "{mod_id}:{}: nome de minério '{ore_name}' não deve conter ':' (use pasta overrides/ para modificar outro mod)",
            entry.path
        ));
    }
    let canonical = canonicalize_resource_id(mod_id, ore_name);
    if let Some(&existing_index) = resolved.ore_index.get(&canonical) {
        return Err(format!(
            "colisão acidental de regra de minério '{canonical}': definida por '{}' e novamente por '{mod_id}' (use override explícito em overrides/)",
            resolved.ores[existing_index].owner_mod
        ));
    }
    let index = resolved.ores.len();
    resolved.ores.push(ResolvedObjectEntry {
        canonical_name: canonical.clone(),
        owner_mod: mod_id.to_string(),
        fields: qualify_ore_object(mod_id, object),
    });
    resolved.ore_index.insert(canonical, index);
    Ok(())
}

fn apply_ore_override(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    ore_index: usize,
    mode: &str,
    object: &Map<String, Value>,
) {
    let mut qualified_patch = qualify_ore_object(mod_id, object);
    qualified_patch.remove("override");
    qualified_patch.remove("mode");
    if mode == "replace" {
        resolved.ores[ore_index].fields = qualified_patch;
        return;
    }
    resolved.ores[ore_index].fields =
        merge_json_objects(&resolved.ores[ore_index].fields, &qualified_patch);
}

fn apply_vegetation_override(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    vegetation_index: usize,
    mode: &str,
    object: &Map<String, Value>,
) {
    let mut qualified_patch = qualify_vegetation_object(mod_id, object);
    qualified_patch.remove("override");
    qualified_patch.remove("mode");
    if mode == "replace" {
        resolved.vegetation[vegetation_index].fields = qualified_patch;
        return;
    }
    let mut merged = merge_json_objects(&resolved.vegetation[vegetation_index].fields, &qualified_patch);
    if qualified_patch.contains_key("block") && !qualified_patch.contains_key("structure") {
        merged.remove("structure");
    }
    if qualified_patch.contains_key("structure") && !qualified_patch.contains_key("block") {
        merged.remove("block");
    }
    resolved.vegetation[vegetation_index].fields = merged;
}

fn apply_override(
    resolved: &mut ResolvedPack,
    mod_id: &str,
    entry: &VmodEntry,
) -> Result<(), String> {
    let parsed: Value = serde_json::from_slice(&entry.data)
        .map_err(|_| format!("{mod_id}:{}: JSON inválido", entry.path))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| format!("{mod_id}:{}: override deve ser um objeto JSON", entry.path))?;
    let target_name = object
        .get("override")
        .and_then(Value::as_str)
        .filter(|value| value.contains(':'))
        .ok_or_else(|| {
            format!(
                "{mod_id}:{}: override exige campo '\"override\": \"namespace:nome\"'",
                entry.path
            )
        })?;

    let mode = match object.get("mode") {
        None => "patch",
        Some(value) => match value.as_str() {
            Some("patch") => "patch",
            Some("replace") => "replace",
            _ => {
                return Err(format!(
                    "{mod_id}:{}: 'mode' de override inválido (esperado 'patch' ou 'replace')",
                    entry.path
                ));
            }
        },
    };

    let vegetation_index = resolved.vegetation_index.get(target_name).copied();
    if entry.path.starts_with("overrides/vegetation/") {
        let Some(index) = vegetation_index else {
            return Err(format!(
                "{mod_id}:{}: espécie de vegetação '{target_name}' não encontrada em nenhum mod anterior",
                entry.path
            ));
        };
        apply_vegetation_override(resolved, mod_id, index, mode, object);
        return Ok(());
    }

    let ore_index = resolved.ore_index.get(target_name).copied();
    if entry.path.starts_with("overrides/ores/") {
        let Some(index) = ore_index else {
            return Err(format!(
                "{mod_id}:{}: regra de minério '{target_name}' não encontrada em nenhum mod anterior",
                entry.path
            ));
        };
        apply_ore_override(resolved, mod_id, index, mode, object);
        return Ok(());
    }

    if let Some(&block_idx) = resolved.block_index.get(target_name) {
        let mut qualified_patch = qualify_block_object(mod_id, object);
        qualified_patch.remove("override");
        qualified_patch.remove("mode");
        if mode == "replace" {
            resolved.blocks[block_idx].fields = qualified_patch;
        } else {
            resolved.blocks[block_idx].fields =
                merge_json_objects(&resolved.blocks[block_idx].fields, &qualified_patch);
        }
        return Ok(());
    }

    if let Some(&biome_idx) = resolved.biome_index.get(target_name) {
        let mut qualified_patch = qualify_biome_object(mod_id, object);
        qualified_patch.remove("override");
        qualified_patch.remove("mode");
        if mode == "replace" {
            resolved.biomes[biome_idx].fields = qualified_patch;
        } else {
            resolved.biomes[biome_idx].fields =
                merge_json_objects(&resolved.biomes[biome_idx].fields, &qualified_patch);
        }
        return Ok(());
    }

    if let Some(&structure_idx) = resolved.structure_index.get(target_name) {
        let fallback_palette = if mode == "patch" {
            resolved.structures[structure_idx]
                .fields
                .get("palette")
                .and_then(Value::as_object)
                .cloned()
        } else {
            None
        };
        let mut qualified_patch =
            qualify_structure_object(mod_id, object, fallback_palette.as_ref());
        qualified_patch.remove("override");
        qualified_patch.remove("mode");
        if mode == "replace" {
            resolved.structures[structure_idx].fields = qualified_patch;
        } else {
            resolved.structures[structure_idx].fields =
                merge_json_objects(&resolved.structures[structure_idx].fields, &qualified_patch);
        }
        return Ok(());
    }

    if let Some(index) = vegetation_index {
        apply_vegetation_override(resolved, mod_id, index, mode, object);
        return Ok(());
    }

    if let Some(index) = ore_index {
        apply_ore_override(resolved, mod_id, index, mode, object);
        return Ok(());
    }

    Err(format!(
        "{mod_id}:{}: alvo de override '{target_name}' não encontrado em nenhum mod anterior",
        entry.path
    ))
}

fn qualify_block_object(mod_id: &str, source: &Map<String, Value>) -> Map<String, Value> {
    let mut result = Map::with_capacity(source.len());
    for (key, value) in source {
        let new_value = match key.as_str() {
            "mesh" => match value.as_str() {
                Some(mesh_string)
                    if !mesh_string.starts_with("builtin:") && !mesh_string.contains(':') =>
                {
                    Value::String(canonicalize_resource_id(mod_id, mesh_string))
                }
                _ => value.clone(),
            },
            "texture" => match value.as_object() {
                Some(faces) if !is_texture_sheet(faces) => Value::Object(
                    faces
                        .iter()
                        .map(|(face_key, face_value)| {
                            (
                                face_key.clone(),
                                qualify_texture_reference(mod_id, face_value),
                            )
                        })
                        .collect(),
                ),
                _ => qualify_texture_reference(mod_id, value),
            },
            "particles" => qualify_particle_emitters(mod_id, value),
            "biome_tint" => match value.as_object() {
                Some(tint_object) => {
                    let mut qualified_tint = tint_object.clone();
                    if let Some(mask_name) = tint_object
                        .get("mask")
                        .and_then(Value::as_str)
                        .filter(|value| !value.is_empty())
                    {
                        qualified_tint.insert(
                            "mask".to_string(),
                            Value::String(canonicalize_resource_id(mod_id, mask_name)),
                        );
                    }
                    Value::Object(qualified_tint)
                }
                None => value.clone(),
            },
            "light" => match value.as_str() {
                Some(light_string) => Value::String(canonicalize_resource_id(mod_id, light_string)),
                None => value.clone(),
            },
            _ => value.clone(),
        };
        result.insert(key.clone(), new_value);
    }
    result
}

fn qualify_texture_reference(mod_id: &str, value: &Value) -> Value {
    match value {
        Value::String(name) => Value::String(canonicalize_resource_id(mod_id, name)),
        Value::Object(sheet) => {
            let mut qualified = sheet.clone();
            if let Some(Value::String(name)) = qualified.get_mut("sheet") {
                *name = canonicalize_resource_id(mod_id, name);
            }
            Value::Object(qualified)
        }
        _ => value.clone(),
    }
}

fn qualify_biome_object(mod_id: &str, source: &Map<String, Value>) -> Map<String, Value> {
    let mut result = Map::with_capacity(source.len());
    for (key, value) in source {
        let new_value = match key.as_str() {
            "surface_block"
            | "subsurface_block"
            | "deep_block"
            | "floor_block"
            | "wall_block"
            | "ceiling_block"
            | "plant_block" => match value.as_str() {
                Some(block_string) if !block_string.is_empty() => {
                    Value::String(canonicalize_resource_id(mod_id, block_string))
                }
                _ => value.clone(),
            },
            "surface_biomes" => match value.as_array() {
                Some(biomes_array) => Value::Array(
                    biomes_array
                        .iter()
                        .map(|item| match item.as_str() {
                            Some(biome_name) if !biome_name.is_empty() => {
                                Value::String(canonicalize_resource_id(mod_id, biome_name))
                            }
                            _ => item.clone(),
                        })
                        .collect(),
                ),
                None => value.clone(),
            },
            "particles" => qualify_particle_emitters(mod_id, value),
            "structures" => match value.as_array() {
                Some(structures_array) => {
                    let qualified_structures = structures_array
                        .iter()
                        .map(|item| match item.as_object() {
                            Some(item_object) => {
                                let mut qualified_item = item_object.clone();
                                if let Some(structure_string) = item_object
                                    .get("structure")
                                    .and_then(Value::as_str)
                                    .filter(|value| !value.is_empty())
                                {
                                    qualified_item.insert(
                                        "structure".to_string(),
                                        Value::String(canonicalize_resource_id(
                                            mod_id,
                                            structure_string,
                                        )),
                                    );
                                }
                                Value::Object(qualified_item)
                            }
                            None => item.clone(),
                        })
                        .collect();
                    Value::Array(qualified_structures)
                }
                None => value.clone(),
            },
            _ => value.clone(),
        };
        result.insert(key.clone(), new_value);
    }
    result
}

fn qualify_vegetation_object(mod_id: &str, source: &Map<String, Value>) -> Map<String, Value> {
    let mut result = Map::with_capacity(source.len());
    for (key, value) in source {
        let new_value = match key.as_str() {
            "name" | "block" | "structure" => qualify_vegetation_reference(mod_id, value),
            "biomes" | "soil" => match value.as_array() {
                Some(array) => Value::Array(
                    array
                        .iter()
                        .map(|item| qualify_vegetation_reference(mod_id, item))
                        .collect(),
                ),
                None => value.clone(),
            },
            "avoid" | "near" => match value.as_array() {
                Some(array) => Value::Array(
                    array
                        .iter()
                        .map(|item| match item.as_object() {
                            Some(item_object) => {
                                let mut qualified_item = item_object.clone();
                                if let Some(species) = item_object.get("species") {
                                    qualified_item.insert(
                                        "species".to_string(),
                                        qualify_vegetation_reference(mod_id, species),
                                    );
                                }
                                Value::Object(qualified_item)
                            }
                            None => item.clone(),
                        })
                        .collect(),
                ),
                None => value.clone(),
            },
            _ => value.clone(),
        };
        result.insert(key.clone(), new_value);
    }
    result
}

fn qualify_vegetation_reference(mod_id: &str, value: &Value) -> Value {
    match value.as_str() {
        Some(reference) if !reference.is_empty() && !reference.starts_with('#') => {
            Value::String(canonicalize_resource_id(mod_id, reference))
        }
        _ => value.clone(),
    }
}

fn qualify_ore_object(mod_id: &str, source: &Map<String, Value>) -> Map<String, Value> {
    let mut result = Map::with_capacity(source.len());
    for (key, value) in source {
        let new_value = match key.as_str() {
            "name" => qualify_vegetation_reference(mod_id, value),
            "block" => qualify_ore_block_reference(mod_id, value),
            "host_blocks" => match value.as_array() {
                Some(array) => Value::Array(
                    array
                        .iter()
                        .map(|item| qualify_ore_block_reference(mod_id, item))
                        .collect(),
                ),
                None => value.clone(),
            },
            "replace_map" => match value.as_array() {
                Some(array) => Value::Array(
                    array
                        .iter()
                        .map(|item| match item.as_object() {
                            Some(entry_obj) => {
                                let mut qualified_entry = entry_obj.clone();
                                if let Some(host) = entry_obj.get("host") {
                                    qualified_entry.insert(
                                        "host".to_string(),
                                        qualify_ore_block_reference(mod_id, host),
                                    );
                                }
                                if let Some(block) = entry_obj.get("block") {
                                    qualified_entry.insert(
                                        "block".to_string(),
                                        qualify_ore_block_reference(mod_id, block),
                                    );
                                }
                                Value::Object(qualified_entry)
                            }
                            None => item.clone(),
                        })
                        .collect(),
                ),
                None => value.clone(),
            },
            "biomes" => match value.as_array() {
                Some(array) => Value::Array(
                    array
                        .iter()
                        .map(|item| qualify_vegetation_reference(mod_id, item))
                        .collect(),
                ),
                None => value.clone(),
            },
            "biome_chances" => match value.as_array() {
                Some(array) => Value::Array(
                    array
                        .iter()
                        .map(|item| match item.as_object() {
                            Some(entry_obj) => {
                                let mut qualified_entry = entry_obj.clone();
                                if let Some(biome) = entry_obj.get("biome") {
                                    qualified_entry.insert(
                                        "biome".to_string(),
                                        qualify_vegetation_reference(mod_id, biome),
                                    );
                                }
                                Value::Object(qualified_entry)
                            }
                            None => item.clone(),
                        })
                        .collect(),
                ),
                None => value.clone(),
            },
            "avoid_blocks" | "near_blocks" => qualify_ore_proximity_list(mod_id, value),
            _ => value.clone(),
        };
        result.insert(key.clone(), new_value);
    }
    result
}

fn qualify_ore_block_reference(mod_id: &str, value: &Value) -> Value {
    match value.as_str() {
        Some("air" | "core:air") => Value::String("core:air".to_string()),
        Some("water" | "core:water") => Value::String("core:water".to_string()),
        Some(reference) if !reference.is_empty() && !reference.starts_with('#') => {
            Value::String(canonicalize_resource_id(mod_id, reference))
        }
        _ => value.clone(),
    }
}

fn qualify_ore_proximity_list(mod_id: &str, value: &Value) -> Value {
    let Some(array) = value.as_array() else {
        return value.clone();
    };
    Value::Array(
        array
            .iter()
            .map(|item| match item.as_object() {
                Some(entry_obj) => {
                    let mut qualified_entry = entry_obj.clone();
                    if let Some(block) = entry_obj.get("block") {
                        qualified_entry.insert(
                            "block".to_string(),
                            qualify_ore_block_reference(mod_id, block),
                        );
                    }
                    Value::Object(qualified_entry)
                }
                None => item.clone(),
            })
            .collect(),
    )
}

fn qualify_structure_block_reference(mod_id: &str, raw_name: &str) -> String {
    if raw_name.is_empty() || raw_name == "." {
        return raw_name.to_string();
    }
    if raw_name == "air" || raw_name == "core:air" {
        return "core:air".to_string();
    }
    canonicalize_resource_id(mod_id, raw_name)
}

fn is_structure_palette_key(
    token: &str,
    active_palette: Option<&Map<String, Value>>,
    fallback_palette: Option<&Map<String, Value>>,
) -> bool {
    active_palette.is_some_and(|palette| palette.contains_key(token))
        || fallback_palette.is_some_and(|palette| palette.contains_key(token))
}

fn qualify_structure_object(
    mod_id: &str,
    source: &Map<String, Value>,
    fallback_palette: Option<&Map<String, Value>>,
) -> Map<String, Value> {
    let active_palette = source.get("palette").and_then(Value::as_object);
    let mut result = Map::with_capacity(source.len());
    for (key, value) in source {
        let new_value = match key.as_str() {
            "handler" => match value.as_str() {
                Some(handler_string) if !handler_string.is_empty() => {
                    Value::String(canonicalize_resource_id(mod_id, handler_string))
                }
                _ => value.clone(),
            },
            "palette" => match value.as_object() {
                Some(palette_object) => {
                    let mut qualified_palette = Map::with_capacity(palette_object.len());
                    for (palette_key, palette_entry) in palette_object {
                        let mapped = match palette_entry.as_str() {
                            Some(block_string) => {
                                Value::String(qualify_structure_block_reference(mod_id, block_string))
                            }
                            None => palette_entry.clone(),
                        };
                        qualified_palette.insert(palette_key.clone(), mapped);
                    }
                    Value::Object(qualified_palette)
                }
                None => value.clone(),
            },
            "voxels" => match value.as_array() {
                Some(voxels_array) => Value::Array(
                    voxels_array
                        .iter()
                        .map(|voxel_value| match voxel_value.as_object() {
                            Some(voxel_object) => {
                                let mut qualified_voxel = voxel_object.clone();
                                if let Some(block_string) =
                                    voxel_object.get("block").and_then(Value::as_str)
                                    && !is_structure_palette_key(
                                        block_string,
                                        active_palette,
                                        fallback_palette,
                                    )
                                {
                                    qualified_voxel.insert(
                                        "block".to_string(),
                                        Value::String(qualify_structure_block_reference(
                                            mod_id,
                                            block_string,
                                        )),
                                    );
                                }
                                Value::Object(qualified_voxel)
                            }
                            None => voxel_value.clone(),
                        })
                        .collect(),
                ),
                None => value.clone(),
            },
            "pieces" => match value.as_array() {
                Some(pieces_array) => Value::Array(
                    pieces_array
                        .iter()
                        .map(|piece_value| match piece_value.as_object() {
                            Some(piece_object) => {
                                let mut qualified_piece = piece_object.clone();
                                if let Some(structure_name) = piece_object
                                    .get("structure")
                                    .and_then(Value::as_str)
                                    .filter(|value| !value.is_empty())
                                {
                                    qualified_piece.insert(
                                        "structure".to_string(),
                                        Value::String(canonicalize_resource_id(
                                            mod_id,
                                            structure_name,
                                        )),
                                    );
                                }
                                Value::Object(qualified_piece)
                            }
                            None => piece_value.clone(),
                        })
                        .collect(),
                ),
                None => value.clone(),
            },
            "layers_y" => match value.as_array() {
                Some(layers_array) => Value::Array(
                    layers_array
                        .iter()
                        .map(|layer_value| match layer_value.as_array() {
                            Some(rows_array) => Value::Array(
                                rows_array
                                    .iter()
                                    .map(|row_value| match row_value.as_array() {
                                        Some(cells_array) => Value::Array(
                                            cells_array
                                                .iter()
                                                .map(|cell_value| match cell_value.as_str() {
                                                    Some(cell_string)
                                                        if !is_structure_palette_key(
                                                            cell_string,
                                                            active_palette,
                                                            fallback_palette,
                                                        ) =>
                                                    {
                                                        Value::String(
                                                            qualify_structure_block_reference(
                                                                mod_id,
                                                                cell_string,
                                                            ),
                                                        )
                                                    }
                                                    _ => cell_value.clone(),
                                                })
                                                .collect(),
                                        ),
                                        None => row_value.clone(),
                                    })
                                    .collect(),
                            ),
                            None => layer_value.clone(),
                        })
                        .collect(),
                ),
                None => value.clone(),
            },
            _ => value.clone(),
        };
        result.insert(key.clone(), new_value);
    }
    result
}

fn merge_json_objects(
    base_object: &Map<String, Value>,
    patch_object: &Map<String, Value>,
) -> Map<String, Value> {
    let mut merged = base_object.clone();
    for (key, patch_value) in patch_object {
        if let Some(Value::Object(base_sub)) = merged.get(key)
            && let Value::Object(patch_sub) = patch_value
        {
            merged.insert(key.clone(), Value::Object(merge_json_objects(base_sub, patch_sub)));
            continue;
        }
        merged.insert(key.clone(), patch_value.clone());
    }
    merged
}

fn assign_block_ids(
    resolved: &mut ResolvedPack,
    loaded_mods: &[LoadedMod],
    previous_ids: &Map<String, Value>,
) -> Result<(), String> {
    let mut used_ids: BTreeMap<u32, String> = BTreeMap::new();
    used_ids.insert(0, "core:air".to_string());
    reserve_previous_block_ids(resolved, previous_ids, &mut used_ids);

    let mut next_free_id: u32 = 1;
    let allocate_next_id =
        |used: &mut BTreeMap<u32, String>, cursor: &mut u32, canonical_name: &str| -> Result<u32, String> {
            while used.contains_key(cursor) {
                *cursor += 1;
            }
            if *cursor as usize > MAX_BLOCK_ID {
                return Err(format!("limite de formato de {MAX_BLOCK_ID} blocos excedido"));
            }
            let allocated = *cursor;
            used.insert(allocated, canonical_name.to_string());
            *cursor += 1;
            Ok(allocated)
        };

    for mod_entry in loaded_mods {
        let mod_id = &mod_entry.archive.mod_id;
        let mut ordered_seen: BTreeSet<String> = BTreeSet::new();

        for short_name in &mod_entry.manifest.block_order {
            let canonical = canonicalize_resource_id(mod_id, short_name);
            ordered_seen.insert(canonical.clone());
            if let Some(&block_idx) = resolved.block_index.get(&canonical)
                && resolved.blocks[block_idx].assigned_id == 0
            {
                resolved.blocks[block_idx].assigned_id =
                    allocate_next_id(&mut used_ids, &mut next_free_id, &canonical)?;
            }
        }

        let mut remaining: Vec<String> = resolved
            .blocks
            .iter()
            .filter(|block| {
                block.owner_mod == *mod_id
                    && block.assigned_id == 0
                    && !ordered_seen.contains(&block.canonical_name)
            })
            .map(|block| block.canonical_name.clone())
            .collect();
        remaining.sort();
        for canonical in remaining {
            let block_idx = resolved.block_index[&canonical];
            resolved.blocks[block_idx].assigned_id =
                allocate_next_id(&mut used_ids, &mut next_free_id, &canonical)?;
        }
    }

    let max_assigned_id = resolved
        .blocks
        .iter()
        .map(|block| block.assigned_id)
        .max()
        .unwrap_or(0);

    if resolved.blocks.len() > BLOCK_COUNT_WARNING {
        eprintln!(
            "vox-pack AVISO: {} blocos carregados; o formato aceita ate {MAX_BLOCK_ID}",
            resolved.blocks.len()
        );
    }

    resolved.block_id_order = vec![-1; (max_assigned_id + 1) as usize];
    for (block_idx, block) in resolved.blocks.iter().enumerate() {
        resolved.block_id_order[block.assigned_id as usize] = block_idx as i32;
    }
    Ok(())
}

fn assign_fluid_ids(
    resolved: &mut ResolvedPack,
    previous_ids: &Map<String, Value>,
) -> Result<(), String> {
    if resolved.fluids.is_empty() {
        return Ok(());
    }
    let mut used_ids: BTreeMap<u32, String> = BTreeMap::new();
    used_ids.insert(0, EMPTY_FLUID_NAME.to_string());
    used_ids.insert(WATER_FLUID_ID, WATER_FLUID_NAME.to_string());

    let mut assigned: BTreeSet<String> = BTreeSet::new();
    assigned.insert(WATER_FLUID_NAME.to_string());

    let previous_names = sorted_previous_names(previous_ids, true);
    for reserve_present in [true, false] {
        for key in &previous_names {
            let canonical_name = &key[FLUID_IDMAP_PREFIX.len()..];
            if canonical_name.is_empty() || assigned.contains(canonical_name) {
                continue;
            }
            if resolved.fluids.contains_key(canonical_name) != reserve_present {
                continue;
            }
            let Some(fluid_id) = previous_id(previous_ids, key, MAX_FLUID_ID as u32) else {
                continue;
            };
            if used_ids.contains_key(&fluid_id) {
                continue;
            }
            used_ids.insert(fluid_id, canonical_name.to_string());
            assigned.insert(canonical_name.to_string());
            if !reserve_present {
                resolved
                    .absent_fluid_ids
                    .insert(fluid_id, canonical_name.to_string());
            }
        }
    }

    let mut remaining: Vec<String> = resolved
        .fluids
        .keys()
        .filter(|name| !assigned.contains(*name))
        .cloned()
        .collect();
    remaining.sort();
    let mut next_free_id = WATER_FLUID_ID + 1;
    for canonical_name in remaining {
        while used_ids.contains_key(&next_free_id) {
            next_free_id += 1;
        }
        if next_free_id as usize > MAX_FLUID_ID {
            return Err(format!("limite de formato de {MAX_FLUID_ID} fluidos excedido"));
        }
        used_ids.insert(next_free_id, canonical_name);
    }

    let max_assigned_id = used_ids
        .keys()
        .copied()
        .filter(|fluid_id| !resolved.absent_fluid_ids.contains_key(fluid_id))
        .max()
        .unwrap_or(0);
    resolved.fluid_id_order = vec![String::new(); (max_assigned_id + 1) as usize];
    for (fluid_id, canonical_name) in used_ids {
        if fluid_id <= max_assigned_id && !resolved.absent_fluid_ids.contains_key(&fluid_id) {
            resolved.fluid_id_order[fluid_id as usize] = canonical_name;
        }
    }
    Ok(())
}

fn read_previous_ids(previous_idmap_path: Option<&Path>) -> Result<Map<String, Value>, String> {
    let Some(path) = previous_idmap_path else {
        return Ok(Map::new());
    };
    let raw_bytes = fs::read(path).map_err(|error| {
        format!(
            "não foi possível ler --previous-idmap '{}': {error}",
            path.display()
        )
    })?;
    let parsed: Value = serde_json::from_slice(&raw_bytes)
        .map_err(|_| format!("{}: JSON inválido no previous-idmap", path.display()))?;
    parsed
        .as_object()
        .cloned()
        .ok_or_else(|| format!("{}: previous-idmap deve ser objeto JSON", path.display()))
}

fn sorted_previous_names(previous_ids: &Map<String, Value>, is_fluid: bool) -> Vec<String> {
    let mut names: Vec<String> = previous_ids
        .keys()
        .filter(|name| !name.is_empty() && name.starts_with(FLUID_IDMAP_PREFIX) == is_fluid)
        .cloned()
        .collect();
    names.sort();
    names
}

fn previous_id(previous_ids: &Map<String, Value>, name: &str, highest_id: u32) -> Option<u32> {
    let id_integer = previous_ids.get(name)?.as_i64()?;
    if id_integer <= 0 || id_integer > i64::from(highest_id) {
        return None;
    }
    Some(id_integer as u32)
}

fn reserve_previous_block_ids(
    resolved: &mut ResolvedPack,
    previous_ids: &Map<String, Value>,
    used_ids: &mut BTreeMap<u32, String>,
) {
    let canonical_names = sorted_previous_names(previous_ids, false);
    for reserve_present in [true, false] {
        for canonical_name in &canonical_names {
            if canonical_name == "core:air" {
                continue;
            }
            let block_index_option = resolved.block_index.get(canonical_name).copied();
            let present = block_index_option.is_some();
            if present != reserve_present {
                continue;
            }
            let Some(block_id) = previous_id(previous_ids, canonical_name, MAX_BLOCK_ID as u32)
            else {
                continue;
            };
            if used_ids.contains_key(&block_id) {
                continue;
            }
            used_ids.insert(block_id, canonical_name.clone());
            if let Some(block_index) = block_index_option {
                resolved.blocks[block_index].assigned_id = block_id;
            } else {
                resolved
                    .absent_block_ids
                    .insert(block_id, canonical_name.clone());
            }
        }
    }
}
