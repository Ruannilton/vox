use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use thiserror::Error;
use vox_vpack::audio::audio_entry_kind;
use vox_vpack::vmesh::parse_vmesh;
use vox_vpack::vmod::{VmodEntryKind, VmodInputEntry, vmod_decode, vmod_encode};
use vox_vpack::{MAX_ASSET_TEXTURE_DIM, NoiseGraphDocument};

use crate::audio_model::{AudioAsset, SOUND_DIRECTORY, SoundSampleAsset};
use crate::disk_index::{DiskCategory, DiskIndex, write_item_files};
use crate::item_folders::{parse_manifest_document, serialize_manifest_document};
use crate::model::{
    BiomeAsset, BlockAsset, ComponentOrigin, ComponentSchemaAsset, MeshAsset, ModProject,
    PassthroughFile, ProceduralStructureAsset, RawJsonFile, ScriptAsset, ScriptLanguage,
    StaticStructureAsset, SystemSchemaAsset, TextureAsset, WorldgenGraphAsset, WorldgenScriptAsset,
    compute_average_rgba,
};
use crate::ore_model::OreAsset;
use crate::vegetation_model::VegetationAsset;
use crate::wfc_structure::WfcStructureAsset;

#[derive(Debug, Error)]
pub enum StudioIoError {
    #[error("erro de I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("erro de JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("erro de imagem: {0}")]
    Image(#[from] image::ImageError),
    #[error("erro de .vmod: {0}")]
    Vmod(#[from] vox_vpack::vmod::VmodError),
    #[error("erro de .vmesh: {0}")]
    Vmesh(#[from] vox_vpack::vmesh::VmeshError),
    #[error("{0}")]
    Message(String),
}

pub fn load_mod_directory(root: &Path) -> Result<ModProject, StudioIoError> {
    let manifest_path = root.join("mod.json");
    let (manifest, folders) = parse_manifest_document(&std::fs::read(&manifest_path)?)?;

    let mut project = ModProject {
        manifest,
        blocks: Vec::new(),
        biomes: Vec::new(),
        static_structures: Vec::new(),
        procedural_structures: Vec::new(),
        wfc_structures: Vec::new(),
        scripts: Vec::new(),
        ecs_scripts: Vec::new(),
        ecs_components: Vec::new(),
        ecs_systems: Vec::new(),
        dependency_ecs_components: Vec::new(),
        worldgen_scripts: Vec::new(),
        worldgen_graphs: Vec::new(),
        mob_definitions: BTreeMap::new(),
        mob_rigs: BTreeMap::new(),
        blockbench_models: BTreeMap::new(),
        folders,
        raw_other_structures: Vec::new(),
        raw_overrides: Vec::new(),
        raw_emitters: Vec::new(),
        raw_particles: Vec::new(),
        raw_fluids: Vec::new(),
        vegetation: Vec::new(),
        ores: Vec::new(),
        sounds: Vec::new(),
        sound_samples: Vec::new(),
        raw_json_meshes: Vec::new(),
        passthrough_files: Vec::new(),
        dependency_assets: Default::default(),
        disk_index: Default::default(),
        textures: BTreeMap::new(),
        vmeshes: BTreeMap::new(),
        dirty: false,
        source_path: Some(root.to_path_buf()),
    };
    project.disk_index = DiskIndex::new(root);

    for (rel, bytes) in collect_files(root, "textures", ".png")? {
        let logical = rel
            .trim_start_matches("textures/")
            .trim_end_matches(".png")
            .to_string();
        let tex = decode_texture_bytes(logical.clone(), bytes)?;
        project.textures.insert(logical, tex);
    }

    for (rel, bytes) in collect_files(root, "meshes", ".vmesh")? {
        let mesh = decode_vmesh_bytes(rel.clone(), bytes)?;
        project.vmeshes.insert(rel, mesh);
    }

    for (rel, bytes) in collect_files(root, "meshes", ".json")? {
        project.raw_json_meshes.push(RawJsonFile {
            relative_path: rel,
            content: String::from_utf8_lossy(&bytes).into_owned(),
        });
    }

    for (rel, bytes) in collect_files(root, "overrides", ".json")? {
        project.raw_overrides.push(RawJsonFile {
            relative_path: rel,
            content: String::from_utf8_lossy(&bytes).into_owned(),
        });
    }

    for (rel, bytes) in collect_files(root, "emitters", ".json")? {
        project.raw_emitters.push(RawJsonFile {
            relative_path: rel,
            content: String::from_utf8_lossy(&bytes).into_owned(),
        });
    }
    for (rel, bytes) in collect_files(root, "particles", ".json")? {
        project.raw_particles.push(RawJsonFile {
            relative_path: rel,
            content: String::from_utf8_lossy(&bytes).into_owned(),
        });
    }

    for (rel, bytes) in collect_files(root, "vegetation", ".json")? {
        let species = VegetationAsset::parse(
            rel,
            String::from_utf8(bytes).map_err(|error| StudioIoError::Message(error.to_string()))?,
        );
        project.disk_index.record(
            DiskCategory::Vegetation,
            species.relative_path(),
            species.name(),
        );
        project.vegetation.push(species);
    }

    for (rel, bytes) in collect_files(root, "ores", ".json")? {
        let ore = OreAsset::parse(
            rel,
            String::from_utf8(bytes).map_err(|error| StudioIoError::Message(error.to_string()))?,
        );
        project
            .disk_index
            .record(DiskCategory::Ore, ore.relative_path(), ore.name());
        project.ores.push(ore);
    }

    for (rel, bytes) in collect_files(root, "fluids", ".json")? {
        project.raw_fluids.push(RawJsonFile {
            relative_path: rel,
            content: String::from_utf8(bytes)
                .map_err(|error| StudioIoError::Message(error.to_string()))?,
        });
    }

    for (subdirectory, extension, kind) in [
        ("scripts", ".h", VmodEntryKind::ScriptSource),
        ("ecs", ".h", VmodEntryKind::EcsScriptSource),
        ("wasm", ".wasm", VmodEntryKind::WasmModule),
    ] {
        for (rel, bytes) in collect_files(root, subdirectory, extension)? {
            project.passthrough_files.push(PassthroughFile {
                kind,
                relative_path: rel,
                bytes,
            });
        }
    }

    for extension in [".json", ".ogg"] {
        for (rel, bytes) in collect_files(root, SOUND_DIRECTORY, extension)? {
            if let Some(kind) = audio_entry_kind(&rel) {
                add_audio_entry(&mut project, kind, rel, bytes)?;
            }
        }
    }

    for (rel, bytes) in collect_files(root, "blocks", ".json")? {
        let value: Value = serde_json::from_slice(&bytes)?;
        for document in block_documents(&value) {
            let block = BlockAsset::from_json_value(document).map_err(StudioIoError::Message)?;
            project
                .disk_index
                .record(DiskCategory::Block, &rel, &block.name);
            project.blocks.push(block);
        }
    }

    for (rel, bytes) in collect_files(root, "biomes", ".json")? {
        let value: Value = serde_json::from_slice(&bytes)?;
        let biome = BiomeAsset::from_json_value(&value).map_err(StudioIoError::Message)?;
        project
            .disk_index
            .record(DiskCategory::Biome, &rel, &biome.name);
        project.biomes.push(biome);
    }

    for (rel, bytes) in collect_files(root, "structures", ".json")? {
        let value: Value = serde_json::from_slice(&bytes)?;
        let kind = value.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind == "static" {
            let structure =
                StaticStructureAsset::from_json_value(&value).map_err(StudioIoError::Message)?;
            project
                .disk_index
                .record(DiskCategory::Structure, &rel, &structure.name);
            project.static_structures.push(structure);
        } else if kind == "procedural" {
            let structure = ProceduralStructureAsset::from_json_value(&value)
                .map_err(StudioIoError::Message)?;
            project
                .disk_index
                .record(DiskCategory::Structure, &rel, &structure.name);
            project.procedural_structures.push(structure);
        } else if kind == "wfc" {
            let area =
                WfcStructureAsset::from_json_value(&value).map_err(StudioIoError::Message)?;
            project
                .disk_index
                .record(DiskCategory::Structure, &rel, &area.name);
            project.wfc_structures.push(area);
        } else {
            project
                .disk_index
                .record(DiskCategory::Structure, &rel, &rel);
            project.raw_other_structures.push(RawJsonFile {
                relative_path: rel,
                content: String::from_utf8_lossy(&bytes).into_owned(),
            });
        }
    }

    let mut script_map: BTreeMap<String, ScriptAsset> = BTreeMap::new();
    for (rel, bytes) in collect_files(root, "scripts", ".rs")? {
        let stem = script_stem_from_path(&rel, ".rs");
        project.disk_index.record(DiskCategory::Script, &rel, &stem);
        let entry = script_map
            .entry(stem.clone())
            .or_insert_with(|| ScriptAsset {
                name: stem,
                language: ScriptLanguage::Rust,
                source: String::new(),
                wasm_bytes: None,
                last_compile_log: String::new(),
                last_compile_ok: None,
            });
        entry.language = ScriptLanguage::Rust;
        entry.source = String::from_utf8_lossy(&bytes).into_owned();
    }
    for (rel, bytes) in collect_files(root, "scripts", ".c")? {
        let stem = script_stem_from_path(&rel, ".c");
        project.disk_index.record(DiskCategory::Script, &rel, &stem);
        let entry = script_map
            .entry(stem.clone())
            .or_insert_with(|| ScriptAsset {
                name: stem,
                language: ScriptLanguage::C,
                source: String::new(),
                wasm_bytes: None,
                last_compile_log: String::new(),
                last_compile_ok: None,
            });
        if entry.language == ScriptLanguage::Rust && !entry.source.is_empty() {
            project
                .disk_index
                .forget(&format!("scripts/{}.rs", entry.name));
        }
        entry.language = ScriptLanguage::C;
        entry.source = String::from_utf8_lossy(&bytes).into_owned();
    }
    for (rel, bytes) in collect_files(root, "scripts", ".wasm")? {
        let stem = script_stem_from_path(&rel, ".wasm");
        project.disk_index.record(DiskCategory::Script, &rel, &stem);
        let entry = script_map
            .entry(stem.clone())
            .or_insert_with(|| ScriptAsset {
                name: stem,
                language: ScriptLanguage::Rust,
                source: String::new(),
                wasm_bytes: None,
                last_compile_log: String::new(),
                last_compile_ok: None,
            });
        entry.wasm_bytes = Some(bytes);
        entry.last_compile_ok = Some(true);
    }
    project.scripts = script_map.into_values().collect();

    let mut ecs_script_map: BTreeMap<String, ScriptAsset> = BTreeMap::new();
    for (rel, bytes) in collect_files(root, "ecs", ".rs")? {
        let stem = script_stem_from_path(&rel, ".rs");
        let entry = ecs_script_map
            .entry(stem.clone())
            .or_insert_with(|| ScriptAsset {
                name: stem,
                language: ScriptLanguage::Rust,
                source: String::new(),
                wasm_bytes: None,
                last_compile_log: String::new(),
                last_compile_ok: None,
            });
        entry.language = ScriptLanguage::Rust;
        entry.source = String::from_utf8_lossy(&bytes).into_owned();
    }
    for (rel, bytes) in collect_files(root, "ecs", ".c")? {
        let stem = script_stem_from_path(&rel, ".c");
        let entry = ecs_script_map
            .entry(stem.clone())
            .or_insert_with(|| ScriptAsset {
                name: stem,
                language: ScriptLanguage::C,
                source: String::new(),
                wasm_bytes: None,
                last_compile_log: String::new(),
                last_compile_ok: None,
            });
        entry.language = ScriptLanguage::C;
        entry.source = String::from_utf8_lossy(&bytes).into_owned();
    }
    for (rel, bytes) in collect_files(root, "ecs", ".wasm")? {
        let stem = script_stem_from_path(&rel, ".wasm");
        let entry = ecs_script_map
            .entry(stem.clone())
            .or_insert_with(|| ScriptAsset {
                name: stem,
                language: ScriptLanguage::Rust,
                source: String::new(),
                wasm_bytes: None,
                last_compile_log: String::new(),
                last_compile_ok: None,
            });
        entry.wasm_bytes = Some(bytes);
        entry.last_compile_ok = Some(true);
    }
    project.ecs_scripts = ecs_script_map.into_values().collect();

    for (_rel, bytes) in collect_files(root, "ecs/components", ".component.json")? {
        if let Ok(mut comp) = serde_json::from_slice::<ComponentSchemaAsset>(&bytes) {
            comp.origin = ComponentOrigin::Local;
            project.ecs_components.push(comp);
        }
    }
    project.ecs_components.sort_by(|a, b| a.id.cmp(&b.id));

    for (_rel, bytes) in collect_files(root, "ecs/systems", ".system.json")? {
        if let Ok(sys) = serde_json::from_slice::<SystemSchemaAsset>(&bytes) {
            project.ecs_systems.push(sys);
        }
    }
    project.ecs_systems.sort_by(|a, b| a.id.cmp(&b.id));

    load_dependencies(&mut project, root)?;

    for (rel, bytes) in collect_files(root, "worldgen", ".slang")? {
        let stem = rel
            .trim_start_matches("worldgen/")
            .trim_end_matches(".slang")
            .to_string();
        project
            .disk_index
            .record(DiskCategory::WorldgenScript, &rel, &stem);
        project.worldgen_scripts.push(WorldgenScriptAsset {
            name: stem,
            source: String::from_utf8_lossy(&bytes).into_owned(),
            last_validate_log: String::new(),
            last_validate_ok: None,
        });
    }
    project.worldgen_scripts.sort_by(|a, b| a.name.cmp(&b.name));

    for (rel, bytes) in collect_files(root, "worldgen/graphs", ".vgraph.json")? {
        let stem = rel
            .trim_start_matches("worldgen/graphs/")
            .trim_end_matches(".vgraph.json")
            .to_string();
        let document: NoiseGraphDocument = serde_json::from_slice(&bytes)?;
        project
            .disk_index
            .record(DiskCategory::WorldgenGraph, &rel, &stem);
        project.worldgen_graphs.push(WorldgenGraphAsset {
            name: stem,
            document,
            dirty: false,
        });
    }
    project.worldgen_graphs.sort_by(|a, b| a.name.cmp(&b.name));

    for (rel, bytes) in collect_files(root, "mobs", ".json")? {
        if rel.starts_with("mobs/rigs/") || rel.starts_with("mobs/models/") || rel.ends_with(".rig.json") {
            continue;
        }
        let stem = rel
            .trim_start_matches("mobs/")
            .trim_end_matches(".json")
            .to_string();
        project.disk_index.record(DiskCategory::Mob, &rel, &stem);
        project
            .mob_definitions
            .insert(stem, String::from_utf8_lossy(&bytes).into_owned());
    }
    for (rel, bytes) in collect_files(root, "mobs/rigs", ".rig.json")? {
        let stem = rel
            .trim_start_matches("mobs/rigs/")
            .trim_end_matches(".rig.json")
            .to_string();
        project
            .mob_rigs
            .insert(stem, String::from_utf8_lossy(&bytes).into_owned());
    }
    for (rel, bytes) in collect_files(root, "mobs/models", ".bbmodel")? {
        let stem = rel
            .trim_start_matches("mobs/models/")
            .trim_end_matches(".bbmodel")
            .to_string();
        project
            .blockbench_models
            .insert(stem, String::from_utf8_lossy(&bytes).into_owned());
    }
    for (rel, bytes) in collect_files(root, "models", ".bbmodel")? {
        let stem = rel
            .trim_start_matches("models/")
            .trim_end_matches(".bbmodel")
            .to_string();
        project
            .blockbench_models
            .entry(stem)
            .or_insert_with(|| String::from_utf8_lossy(&bytes).into_owned());
    }

    order_blocks_by_manifest(&mut project);
    project.sync_block_order();
    Ok(project)
}

pub fn save_mod_directory(project: &mut ModProject, root: &Path) -> Result<(), StudioIoError> {
    std::fs::create_dir_all(root)?;
    let manifest_bytes = serialize_manifest_document(project)?;
    std::fs::write(root.join("mod.json"), manifest_bytes)?;

    write_item_files(project, root)?;

    for file in &project.passthrough_files {
        write_single_file(&root.join(&file.relative_path), &file.bytes)?;
    }
    for raw in &project.raw_fluids {
        write_single_file(&root.join(&raw.relative_path), raw.content.as_bytes())?;
    }

    let mut ecs_script_files: Vec<(String, Vec<u8>)> = Vec::new();
    for script in &project.ecs_scripts {
        if !script.source.is_empty() {
            ecs_script_files.push((
                format!("ecs/{}.{}", script.name, script.language.extension()),
                script.source.as_bytes().to_vec(),
            ));
        }
        if let Some(wasm_bytes) = &script.wasm_bytes {
            ecs_script_files.push((format!("ecs/{}.wasm", script.name), wasm_bytes.clone()));
        }
    }
    if !ecs_script_files.is_empty() {
        write_category_dir(root, "ecs", &ecs_script_files)?;
    }

    let ecs_component_files: Vec<(String, Vec<u8>)> = project
        .ecs_components
        .iter()
        .map(|comp| {
            let bytes = serde_json::to_vec_pretty(comp).unwrap_or_default();
            (format!("ecs/components/{}.component.json", comp.stem()), bytes)
        })
        .collect();
    if !ecs_component_files.is_empty() || root.join("ecs/components").exists() {
        write_category_dir(root, "ecs/components", &ecs_component_files)?;
        prune_removed_files(
            &root.join("ecs/components"),
            ".component.json",
            root,
            &ecs_component_files,
        )?;
    }

    let ecs_system_files: Vec<(String, Vec<u8>)> = project
        .ecs_systems
        .iter()
        .map(|sys| {
            let bytes = serde_json::to_vec_pretty(sys).unwrap_or_default();
            (format!("ecs/systems/{}.system.json", sys.stem()), bytes)
        })
        .collect();
    if !ecs_system_files.is_empty() || root.join("ecs/systems").exists() {
        write_category_dir(root, "ecs/systems", &ecs_system_files)?;
        prune_removed_files(
            &root.join("ecs/systems"),
            ".system.json",
            root,
            &ecs_system_files,
        )?;
    }

    let mut mesh_files: Vec<(String, Vec<u8>)> = project
        .vmeshes
        .values()
        .map(|m| (m.logical_path.clone(), m.raw_bytes.clone()))
        .collect();
    for raw in &project.raw_json_meshes {
        mesh_files.push((raw.relative_path.clone(), raw.content.as_bytes().to_vec()));
    }
    if !mesh_files.is_empty() {
        write_category_dir(root, "meshes", &mesh_files)?;
    }

    let texture_files: Vec<(String, Vec<u8>)> = project
        .textures
        .values()
        .map(|t| {
            (
                format!("textures/{}.png", t.logical_name),
                t.png_bytes.clone(),
            )
        })
        .collect();
    if !texture_files.is_empty() {
        write_category_dir(root, "textures", &texture_files)?;
    }

    if !project.raw_overrides.is_empty() {
        let files: Vec<(String, Vec<u8>)> = project
            .raw_overrides
            .iter()
            .map(|r| (r.relative_path.clone(), r.content.as_bytes().to_vec()))
            .collect();
        write_category_dir(root, "overrides", &files)?;
    }
    if !project.raw_emitters.is_empty() {
        let files: Vec<(String, Vec<u8>)> = project
            .raw_emitters
            .iter()
            .map(|r| (r.relative_path.clone(), r.content.as_bytes().to_vec()))
            .collect();
        write_category_dir(root, "emitters", &files)?;
    }
    if !project.raw_particles.is_empty() {
        let files: Vec<(String, Vec<u8>)> = project
            .raw_particles
            .iter()
            .map(|r| (r.relative_path.clone(), r.content.as_bytes().to_vec()))
            .collect();
        write_category_dir(root, "particles", &files)?;
    }

    if root.join("mobs").is_dir() {
        let files: Vec<(String, Vec<u8>)> = project
            .mob_definitions
            .iter()
            .map(|(name, json)| (format!("mobs/{name}.json"), json.as_bytes().to_vec()))
            .collect();
        prune_removed_mob_files(&root.join("mobs"), root, &files)?;
    }
    if !project.mob_rigs.is_empty() {
        let files: Vec<(String, Vec<u8>)> = project
            .mob_rigs
            .iter()
            .map(|(name, json)| (format!("mobs/rigs/{name}.rig.json"), json.as_bytes().to_vec()))
            .collect();
        write_category_dir(root, "mobs/rigs", &files)?;
    }
    if !project.blockbench_models.is_empty() {
        let files: Vec<(String, Vec<u8>)> = project
            .blockbench_models
            .iter()
            .map(|(name, json)| (format!("mobs/models/{name}.bbmodel"), json.as_bytes().to_vec()))
            .collect();
        write_category_dir(root, "mobs/models", &files)?;
    }

    Ok(())
}

pub fn save_single_ecs_component_file(
    root: &Path,
    comp: &ComponentSchemaAsset,
) -> Result<(), StudioIoError> {
    let bytes = serde_json::to_vec_pretty(comp)?;
    let path = root
        .join("ecs/components")
        .join(format!("{}.component.json", comp.stem()));
    write_single_file(&path, &bytes)
}

pub fn save_single_ecs_system_file(
    root: &Path,
    sys: &SystemSchemaAsset,
) -> Result<(), StudioIoError> {
    let bytes = serde_json::to_vec_pretty(sys)?;
    let path = root
        .join("ecs/systems")
        .join(format!("{}.system.json", sys.stem()));
    write_single_file(&path, &bytes)
}

pub(crate) fn write_single_file(path: &Path, bytes: &[u8]) -> Result<(), StudioIoError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

fn prune_removed_mob_files(
    dir: &Path,
    root: &Path,
    kept_files: &[(String, Vec<u8>)],
) -> Result<(), StudioIoError> {
    if !dir.is_dir() {
        return Ok(());
    }
    let kept: std::collections::HashSet<PathBuf> =
        kept_files.iter().map(|(rel, _)| root.join(rel)).collect();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().to_string();
        if file_name.ends_with(".json") && !file_name.ends_with(".rig.json") && !kept.contains(&path)
        {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

pub(crate) fn block_documents(value: &Value) -> Vec<&Value> {
    match value.get("blocks").unwrap_or(value) {
        Value::Array(documents) => documents.iter().collect(),
        document => vec![document],
    }
}

pub fn load_vmod_file(path: &Path) -> Result<ModProject, StudioIoError> {
    let raw_bytes = std::fs::read(path)?;
    let archive = vmod_decode(&raw_bytes)?;

    let manifest_entry = archive
        .entries
        .iter()
        .find(|e| e.kind == VmodEntryKind::Manifest)
        .ok_or_else(|| StudioIoError::Message("mod.json ausente no .vmod".to_string()))?;
    let (manifest, folders) = parse_manifest_document(&manifest_entry.data)?;

    let mut project = ModProject {
        manifest,
        blocks: Vec::new(),
        biomes: Vec::new(),
        static_structures: Vec::new(),
        procedural_structures: Vec::new(),
        wfc_structures: Vec::new(),
        scripts: Vec::new(),
        ecs_scripts: Vec::new(),
        ecs_components: Vec::new(),
        ecs_systems: Vec::new(),
        dependency_ecs_components: Vec::new(),
        worldgen_scripts: Vec::new(),
        worldgen_graphs: Vec::new(),
        mob_definitions: BTreeMap::new(),
        mob_rigs: BTreeMap::new(),
        blockbench_models: BTreeMap::new(),
        folders,
        raw_other_structures: Vec::new(),
        raw_overrides: Vec::new(),
        raw_emitters: Vec::new(),
        raw_particles: Vec::new(),
        raw_fluids: Vec::new(),
        vegetation: Vec::new(),
        ores: Vec::new(),
        sounds: Vec::new(),
        sound_samples: Vec::new(),
        raw_json_meshes: Vec::new(),
        passthrough_files: Vec::new(),
        dependency_assets: Default::default(),
        disk_index: Default::default(),
        textures: BTreeMap::new(),
        vmeshes: BTreeMap::new(),
        dirty: false,
        source_path: Some(path.to_path_buf()),
    };

    for entry in archive.entries {
        if is_passthrough_entry(entry.kind, &entry.path) {
            project.passthrough_files.push(PassthroughFile {
                kind: entry.kind,
                relative_path: entry.path,
                bytes: entry.data,
            });
            continue;
        }
        match entry.kind {
            VmodEntryKind::Manifest => {}
            VmodEntryKind::WorldgenSlang => {
                let stem = entry
                    .path
                    .trim_start_matches("worldgen/")
                    .trim_end_matches(".slang")
                    .to_string();
                project.worldgen_scripts.push(WorldgenScriptAsset {
                    name: stem,
                    source: String::from_utf8_lossy(&entry.data).into_owned(),
                    last_validate_log: String::new(),
                    last_validate_ok: None,
                });
            }
            VmodEntryKind::WorldgenGraph => {
                let stem = entry
                    .path
                    .trim_start_matches("worldgen/graphs/")
                    .trim_end_matches(".vgraph.json")
                    .to_string();
                let document: NoiseGraphDocument = serde_json::from_slice(&entry.data)?;
                project.worldgen_graphs.push(WorldgenGraphAsset {
                    name: stem,
                    document,
                    dirty: false,
                });
            }
            VmodEntryKind::TexturePng => {
                let logical = entry
                    .path
                    .trim_start_matches("textures/")
                    .trim_end_matches(".png")
                    .to_string();
                let tex = decode_texture_bytes(logical.clone(), entry.data)?;
                project.textures.insert(logical, tex);
            }
            VmodEntryKind::MeshVmesh => {
                let mesh = decode_vmesh_bytes(entry.path.clone(), entry.data)?;
                project.vmeshes.insert(entry.path, mesh);
            }
            VmodEntryKind::MeshJson => {
                project.raw_json_meshes.push(RawJsonFile {
                    relative_path: entry.path,
                    content: String::from_utf8_lossy(&entry.data).into_owned(),
                });
            }
            VmodEntryKind::OverrideJson => {
                project.raw_overrides.push(RawJsonFile {
                    relative_path: entry.path,
                    content: String::from_utf8_lossy(&entry.data).into_owned(),
                });
            }
            VmodEntryKind::EmitterJson => {
                project.raw_emitters.push(RawJsonFile {
                    relative_path: entry.path,
                    content: String::from_utf8_lossy(&entry.data).into_owned(),
                });
            }
            VmodEntryKind::ParticleJson => {
                project.raw_particles.push(RawJsonFile {
                    relative_path: entry.path,
                    content: String::from_utf8_lossy(&entry.data).into_owned(),
                });
            }
            VmodEntryKind::FluidJson => {
                project.raw_fluids.push(RawJsonFile {
                    relative_path: entry.path,
                    content: String::from_utf8_lossy(&entry.data).into_owned(),
                });
            }
            VmodEntryKind::VegetationJson => {
                project.vegetation.push(VegetationAsset::parse(
                    entry.path,
                    String::from_utf8(entry.data)
                        .map_err(|error| StudioIoError::Message(error.to_string()))?,
                ));
            }
            VmodEntryKind::OreJson => {
                project.ores.push(OreAsset::parse(
                    entry.path,
                    String::from_utf8(entry.data)
                        .map_err(|error| StudioIoError::Message(error.to_string()))?,
                ));
            }
            VmodEntryKind::BlockJson => {
                let value: Value = serde_json::from_slice(&entry.data)?;
                for document in block_documents(&value) {
                    let block =
                        BlockAsset::from_json_value(document).map_err(StudioIoError::Message)?;
                    project.blocks.push(block);
                }
            }
            VmodEntryKind::BiomeJson => {
                let value: Value = serde_json::from_slice(&entry.data)?;
                let biome = BiomeAsset::from_json_value(&value).map_err(StudioIoError::Message)?;
                project.biomes.push(biome);
            }
            VmodEntryKind::StructureJson => {
                let value: Value = serde_json::from_slice(&entry.data)?;
                let kind = value.get("kind").and_then(Value::as_str).unwrap_or("");
                if kind == "static" {
                    let structure = StaticStructureAsset::from_json_value(&value)
                        .map_err(StudioIoError::Message)?;
                    project.static_structures.push(structure);
                } else if kind == "procedural" {
                    let structure = ProceduralStructureAsset::from_json_value(&value)
                        .map_err(StudioIoError::Message)?;
                    project.procedural_structures.push(structure);
                } else if kind == "wfc" {
                    let area =
                        WfcStructureAsset::from_json_value(&value).map_err(StudioIoError::Message)?;
                    project.wfc_structures.push(area);
                } else {
                    project.raw_other_structures.push(RawJsonFile {
                        relative_path: entry.path,
                        content: String::from_utf8_lossy(&entry.data).into_owned(),
                    });
                }
            }
            VmodEntryKind::WasmModule => {
                let stem = script_stem_from_path(&entry.path, ".wasm");
                if let Some(existing) = project.scripts.iter_mut().find(|s| s.name == stem) {
                    existing.wasm_bytes = Some(entry.data);
                    existing.last_compile_ok = Some(true);
                } else {
                    project.scripts.push(ScriptAsset {
                        name: stem,
                        language: ScriptLanguage::Rust,
                        source: String::new(),
                        wasm_bytes: Some(entry.data),
                        last_compile_log: String::new(),
                        last_compile_ok: Some(true),
                    });
                }
            }
            VmodEntryKind::ScriptSource => {
                let (language, suffix) = if entry.path.ends_with(".c") {
                    (ScriptLanguage::C, ".c")
                } else if entry.path.ends_with(".rs") {
                    (ScriptLanguage::Rust, ".rs")
                } else {
                    continue;
                };
                let stem = script_stem_from_path(&entry.path, suffix);
                let source = String::from_utf8_lossy(&entry.data).into_owned();
                if let Some(existing) = project.scripts.iter_mut().find(|s| s.name == stem) {
                    existing.language = language;
                    existing.source = source;
                } else {
                    project.scripts.push(ScriptAsset {
                        name: stem,
                        language,
                        source,
                        wasm_bytes: None,
                        last_compile_log: String::new(),
                        last_compile_ok: None,
                    });
                }
            }
            VmodEntryKind::EcsWasmModule => {
                let stem = script_stem_from_path(&entry.path, ".wasm");
                if let Some(existing) = project.ecs_scripts.iter_mut().find(|s| s.name == stem) {
                    existing.wasm_bytes = Some(entry.data);
                } else {
                    project.ecs_scripts.push(ScriptAsset {
                        name: stem,
                        language: ScriptLanguage::Rust,
                        source: String::new(),
                        wasm_bytes: Some(entry.data),
                        last_compile_log: String::new(),
                        last_compile_ok: Some(true),
                    });
                }
            }
            VmodEntryKind::EcsScriptSource => {
                let (language, suffix) = if entry.path.ends_with(".c") {
                    (ScriptLanguage::C, ".c")
                } else if entry.path.ends_with(".rs") {
                    (ScriptLanguage::Rust, ".rs")
                } else {
                    continue;
                };
                let stem = script_stem_from_path(&entry.path, suffix);
                let source = String::from_utf8_lossy(&entry.data).into_owned();
                if let Some(existing) = project.ecs_scripts.iter_mut().find(|s| s.name == stem) {
                    existing.language = language;
                    existing.source = source;
                } else {
                    project.ecs_scripts.push(ScriptAsset {
                        name: stem,
                        language,
                        source,
                        wasm_bytes: None,
                        last_compile_log: String::new(),
                        last_compile_ok: None,
                    });
                }
            }
            VmodEntryKind::MobJson => {
                if let Ok(text) = String::from_utf8(entry.data) {
                    let name = entry
                        .path
                        .strip_prefix("mobs/")
                        .unwrap_or(&entry.path)
                        .strip_suffix(".json")
                        .unwrap_or(&entry.path)
                        .to_string();
                    project.mob_definitions.insert(name, text);
                }
            }
            VmodEntryKind::MobRigJson => {
                if let Ok(text) = String::from_utf8(entry.data) {
                    let name = entry
                        .path
                        .strip_prefix("mobs/rigs/")
                        .unwrap_or(&entry.path)
                        .strip_suffix(".rig.json")
                        .unwrap_or(&entry.path)
                        .to_string();
                    project.mob_rigs.insert(name, text);
                }
            }
            VmodEntryKind::BlockbenchModel => {
                if let Ok(text) = String::from_utf8(entry.data) {
                    let name = entry
                        .path
                        .strip_prefix("mobs/models/")
                        .or_else(|| entry.path.strip_prefix("models/"))
                        .unwrap_or(&entry.path)
                        .strip_suffix(".bbmodel")
                        .unwrap_or(&entry.path)
                        .to_string();
                    project.blockbench_models.insert(name, text);
                }
            }
            VmodEntryKind::EcsComponentJson => {
                if let Ok(mut comp) = serde_json::from_slice::<ComponentSchemaAsset>(&entry.data) {
                    comp.origin = ComponentOrigin::Local;
                    project.ecs_components.push(comp);
                }
            }
            VmodEntryKind::EcsSystemJson => {
                if let Ok(sys) = serde_json::from_slice::<SystemSchemaAsset>(&entry.data) {
                    project.ecs_systems.push(sys);
                }
            }
            VmodEntryKind::UiScreenJson
            | VmodEntryKind::UiStyleJson
            | VmodEntryKind::UiPatchJson
            | VmodEntryKind::UiTexturePng
            | VmodEntryKind::UiFont => {}
            VmodEntryKind::SoundJson
            | VmodEntryKind::AcousticMaterialJson
            | VmodEntryKind::SoundPatchJson
            | VmodEntryKind::AudioZoneJson
            | VmodEntryKind::SoundAssetOgg => {
                add_audio_entry(&mut project, entry.kind, entry.path, entry.data)?;
            }
        }
    }

    project.worldgen_scripts.sort_by(|a, b| a.name.cmp(&b.name));
    project.worldgen_graphs.sort_by(|a, b| a.name.cmp(&b.name));
    order_blocks_by_manifest(&mut project);
    project.sync_block_order();
    Ok(project)
}

pub fn export_vmod_file(project: &ModProject, output_path: &Path) -> Result<(), StudioIoError> {
    let mut owned_entries: Vec<(VmodEntryKind, String, Vec<u8>)> = Vec::new();
    let manifest_bytes = serialize_manifest_document(project)?;
    owned_entries.push((
        VmodEntryKind::Manifest,
        "mod.json".to_string(),
        manifest_bytes,
    ));

    for block in &project.blocks {
        let bytes = serde_json::to_vec_pretty(&block.to_json_value())?;
        owned_entries.push((
            VmodEntryKind::BlockJson,
            format!("blocks/{}.json", block.name),
            bytes,
        ));
    }
    for raw in &project.raw_overrides {
        owned_entries.push((
            VmodEntryKind::OverrideJson,
            raw.relative_path.clone(),
            raw.content.as_bytes().to_vec(),
        ));
    }
    for biome in &project.biomes {
        let bytes = serde_json::to_vec_pretty(&biome.to_json_value())?;
        owned_entries.push((
            VmodEntryKind::BiomeJson,
            format!("biomes/{}.json", biome.name),
            bytes,
        ));
    }
    for raw in &project.raw_emitters {
        owned_entries.push((
            VmodEntryKind::EmitterJson,
            raw.relative_path.clone(),
            raw.content.as_bytes().to_vec(),
        ));
    }
    for raw in &project.raw_particles {
        owned_entries.push((
            VmodEntryKind::ParticleJson,
            raw.relative_path.clone(),
            raw.content.as_bytes().to_vec(),
        ));
    }
    for raw in &project.raw_fluids {
        owned_entries.push((
            VmodEntryKind::FluidJson,
            raw.relative_path.clone(),
            raw.content.as_bytes().to_vec(),
        ));
    }
    for species in &project.vegetation {
        owned_entries.push((
            VmodEntryKind::VegetationJson,
            species.relative_path().to_string(),
            species.content().as_bytes().to_vec(),
        ));
    }
    for ore in &project.ores {
        owned_entries.push((
            VmodEntryKind::OreJson,
            ore.relative_path().to_string(),
            ore.content().as_bytes().to_vec(),
        ));
    }
    for structure in &project.static_structures {
        let bytes = serde_json::to_vec_pretty(&structure.to_json_value())?;
        owned_entries.push((
            VmodEntryKind::StructureJson,
            format!("structures/{}.json", structure.name),
            bytes,
        ));
    }
    for structure in &project.procedural_structures {
        let bytes = serde_json::to_vec_pretty(&structure.to_json_value())?;
        owned_entries.push((
            VmodEntryKind::StructureJson,
            format!("structures/{}.json", structure.name),
            bytes,
        ));
    }
    for area in &project.wfc_structures {
        let bytes = serde_json::to_vec_pretty(&area.to_json_value())?;
        owned_entries.push((
            VmodEntryKind::StructureJson,
            format!("structures/{}.json", area.name),
            bytes,
        ));
    }
    for raw in &project.raw_other_structures {
        owned_entries.push((
            VmodEntryKind::StructureJson,
            raw.relative_path.clone(),
            raw.content.as_bytes().to_vec(),
        ));
    }
    for script in &project.scripts {
        if !script.source.is_empty() {
            owned_entries.push((
                VmodEntryKind::ScriptSource,
                format!("scripts/{}.{}", script.name, script.language.extension()),
                script.source.as_bytes().to_vec(),
            ));
        }
        if let Some(wasm_bytes) = &script.wasm_bytes {
            owned_entries.push((
                VmodEntryKind::WasmModule,
                format!("scripts/{}.wasm", script.name),
                wasm_bytes.clone(),
            ));
        }
    }
    for script in &project.ecs_scripts {
        if !script.source.is_empty() {
            owned_entries.push((
                VmodEntryKind::EcsScriptSource,
                format!("ecs/{}.{}", script.name, script.language.extension()),
                script.source.as_bytes().to_vec(),
            ));
        }
        if let Some(wasm_bytes) = &script.wasm_bytes {
            owned_entries.push((
                VmodEntryKind::EcsWasmModule,
                format!("ecs/{}.wasm", script.name),
                wasm_bytes.clone(),
            ));
        }
    }
    for comp in &project.ecs_components {
        let bytes = serde_json::to_vec_pretty(comp)?;
        owned_entries.push((
            VmodEntryKind::EcsComponentJson,
            format!("ecs/components/{}.component.json", comp.stem()),
            bytes,
        ));
    }
    for sys in &project.ecs_systems {
        let bytes = serde_json::to_vec_pretty(sys)?;
        owned_entries.push((
            VmodEntryKind::EcsSystemJson,
            format!("ecs/systems/{}.system.json", sys.stem()),
            bytes,
        ));
    }
    for wg_script in &project.worldgen_scripts {
        if !wg_script.source.is_empty() {
            owned_entries.push((
                VmodEntryKind::WorldgenSlang,
                format!("worldgen/{}.slang", wg_script.name),
                wg_script.source.as_bytes().to_vec(),
            ));
        }
    }
    for graph in &project.worldgen_graphs {
        let bytes = serde_json::to_vec_pretty(&graph.document)?;
        owned_entries.push((
            VmodEntryKind::WorldgenGraph,
            format!("worldgen/graphs/{}.vgraph.json", graph.name),
            bytes,
        ));
    }
    for (name, json) in &project.mob_definitions {
        owned_entries.push((
            VmodEntryKind::MobJson,
            format!("mobs/{name}.json"),
            json.as_bytes().to_vec(),
        ));
    }
    for (name, json) in &project.mob_rigs {
        owned_entries.push((
            VmodEntryKind::MobRigJson,
            format!("mobs/rigs/{name}.rig.json"),
            json.as_bytes().to_vec(),
        ));
    }
    for (name, json) in &project.blockbench_models {
        owned_entries.push((
            VmodEntryKind::BlockbenchModel,
            format!("mobs/models/{name}.bbmodel"),
            json.as_bytes().to_vec(),
        ));
    }
    for raw in &project.raw_json_meshes {
        owned_entries.push((
            VmodEntryKind::MeshJson,
            raw.relative_path.clone(),
            raw.content.as_bytes().to_vec(),
        ));
    }
    for asset in &project.sounds {
        owned_entries.push((
            asset.entry_kind(),
            asset.relative_path().to_string(),
            asset.content().as_bytes().to_vec(),
        ));
    }
    for sample in &project.sound_samples {
        owned_entries.push((
            VmodEntryKind::SoundAssetOgg,
            sample.relative_path.clone(),
            sample.data.to_vec(),
        ));
    }
    for file in &project.passthrough_files {
        owned_entries.push((file.kind, file.relative_path.clone(), file.bytes.clone()));
    }
    for mesh in project.vmeshes.values() {
        owned_entries.push((
            VmodEntryKind::MeshVmesh,
            mesh.logical_path.clone(),
            mesh.raw_bytes.clone(),
        ));
    }
    for tex in project.textures.values() {
        owned_entries.push((
            VmodEntryKind::TexturePng,
            format!("textures/{}.png", tex.logical_name),
            tex.png_bytes.clone(),
        ));
    }

    let input_entries: Vec<VmodInputEntry<'_>> = owned_entries
        .iter()
        .map(|(kind, path, data)| VmodInputEntry {
            kind: *kind,
            path: path.as_str(),
            data: data.as_slice(),
        })
        .collect();

    let encoded = vmod_encode(
        &project.manifest.id,
        &project.manifest.version,
        &input_entries,
    )?;
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(output_path, encoded)?;
    Ok(())
}

pub fn import_bbmodel_file(path: &Path) -> Result<(String, String), StudioIoError> {
    let raw_json = std::fs::read_to_string(path)?;
    vox_vpack::bbmodel::parse_bbmodel_json(&raw_json).map_err(StudioIoError::Message)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("modelo")
        .to_string();
    Ok((stem, raw_json))
}

pub fn import_texture_png(
    path: &Path,
    logical_name_override: Option<&str>,
) -> Result<TextureAsset, StudioIoError> {
    let bytes = std::fs::read(path)?;
    let logical_name = logical_name_override
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("textura")
                .to_lowercase()
        });
    decode_texture_bytes(logical_name, bytes)
}

pub fn import_magicavoxel_vox(
    vox_path: &Path,
    mesh_name: &str,
    lod_levels: u32,
    vox2vmesh_override: Option<&Path>,
) -> Result<MeshAsset, StudioIoError> {
    let converter = match vox2vmesh_override {
        Some(path) => path.to_path_buf(),
        None => locate_vox2vmesh_executable().ok_or_else(|| {
            StudioIoError::Message(
                "vox2vmesh nao encontrado (esperado em tools/vox2vmesh/ ou no PATH)".to_string(),
            )
        })?,
    };

    let clean_name = sanitize_asset_stem(mesh_name);
    let temp_dir =
        std::env::temp_dir().join(format!("vox_mod_studio_convert_{}", std::process::id()));
    std::fs::create_dir_all(&temp_dir)?;
    let out_prefix = temp_dir.join(&clean_name);
    let output = Command::new(&converter)
        .arg(vox_path)
        .arg(&out_prefix)
        .arg(lod_levels.clamp(1, 4).to_string())
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(StudioIoError::Message(format!(
            "vox2vmesh falhou: {} {}",
            stderr.trim(),
            stdout.trim()
        )));
    }

    let vmesh_path = temp_dir.join(format!("{clean_name}.vmesh"));
    let vmesh_bytes = std::fs::read(&vmesh_path)?;
    let _ = std::fs::remove_file(&vmesh_path);
    let logical_path = format!("meshes/{clean_name}.vmesh");
    decode_vmesh_bytes(logical_path, vmesh_bytes)
}

pub fn locate_vox2vmesh_executable() -> Option<PathBuf> {
    let executable_name = format!("vox2vmesh{}", std::env::consts::EXE_SUFFIX);
    let relative_path = format!("tools/vox2vmesh/{executable_name}");
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join(&relative_path));
        candidates.push(cwd.join("..").join(&relative_path));
        candidates.push(cwd.join("../..").join(&relative_path));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(&executable_name));
        candidates.push(dir.join("../..").join(&relative_path));
    }
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../vox2vmesh")
            .join(&executable_name),
    );
    if let Some(found) = candidates.into_iter().find(|path| path.is_file()) {
        return Some(found);
    }
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|directory| directory.join(&executable_name))
        .find(|candidate| candidate.is_file())
}

fn add_audio_entry(
    project: &mut ModProject,
    kind: VmodEntryKind,
    relative_path: String,
    bytes: Vec<u8>,
) -> Result<(), StudioIoError> {
    if kind == VmodEntryKind::SoundAssetOgg {
        let sample = SoundSampleAsset::new(relative_path, bytes);
        project
            .disk_index
            .record(DiskCategory::SoundAsset, &sample.relative_path, sample.name());
        project.sound_samples.push(sample);
        return Ok(());
    }
    let content =
        String::from_utf8(bytes).map_err(|error| StudioIoError::Message(error.to_string()))?;
    let asset = AudioAsset::parse(relative_path, content);
    project
        .disk_index
        .record(DiskCategory::Sound, asset.relative_path(), asset.item_name());
    project.sounds.push(asset);
    Ok(())
}

fn is_passthrough_entry(kind: VmodEntryKind, path: &str) -> bool {
    match kind {
        VmodEntryKind::ScriptSource | VmodEntryKind::EcsScriptSource => path.ends_with(".h"),
        VmodEntryKind::WasmModule => path.starts_with("wasm/"),
        _ => false,
    }
}

fn load_dependencies(project: &mut ModProject, root: &Path) -> Result<(), StudioIoError> {
    let Some(mods_directory) = std::path::absolute(root)?.parent().map(Path::to_path_buf) else {
        return Ok(());
    };
    for dependency in &project.manifest.dependencies {
        let directory = mods_directory.join(dependency);
        if !directory.is_dir() {
            continue;
        }
        for (_rel, bytes) in collect_files(&directory, "ecs/components", ".component.json")? {
            if let Ok(mut component) = serde_json::from_slice::<ComponentSchemaAsset>(&bytes) {
                component.origin = ComponentOrigin::Dependency;
                project.dependency_ecs_components.push(component);
            }
        }
        let assets = &mut project.dependency_assets;
        assets.available.insert(dependency.clone());
        for (rel, bytes) in collect_files(&directory, "textures", ".png")? {
            let logical = rel.trim_start_matches("textures/").trim_end_matches(".png");
            let name = format!("{dependency}:{logical}");
            let texture = decode_texture_bytes(name.clone(), bytes)?;
            assets.textures.insert(name, texture);
        }
        for (rel, bytes) in collect_files(&directory, "meshes", ".vmesh")? {
            let name = format!("{dependency}:{rel}");
            let mesh = decode_vmesh_bytes(name.clone(), bytes)?;
            assets.vmeshes.insert(name, mesh);
        }
        for (rel, _) in collect_files(&directory, "meshes", ".json")? {
            assets.json_meshes.insert(format!("{dependency}:{rel}"));
        }
    }
    project
        .dependency_ecs_components
        .sort_by(|a, b| a.id.cmp(&b.id));
    Ok(())
}

fn decode_texture_bytes(
    logical_name: String,
    png_bytes: Vec<u8>,
) -> Result<TextureAsset, StudioIoError> {
    let dynamic = image::load_from_memory(&png_bytes)?;
    let rgba = dynamic.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 || width > MAX_ASSET_TEXTURE_DIM || height > MAX_ASSET_TEXTURE_DIM
    {
        return Err(StudioIoError::Message(format!(
            "textura '{}' com dimensoes invalidas {}x{} (max {}x{})",
            logical_name, width, height, MAX_ASSET_TEXTURE_DIM, MAX_ASSET_TEXTURE_DIM
        )));
    }
    let rgba_pixels = rgba.into_raw();
    let average_rgba = compute_average_rgba(&rgba_pixels);
    Ok(TextureAsset {
        logical_name,
        png_bytes,
        width,
        height,
        rgba_pixels,
        average_rgba,
    })
}

fn decode_vmesh_bytes(
    logical_path: String,
    raw_bytes: Vec<u8>,
) -> Result<MeshAsset, StudioIoError> {
    parse_vmesh(&raw_bytes)?;
    Ok(MeshAsset {
        logical_path,
        raw_bytes,
    })
}

fn collect_files(
    root: &Path,
    subdir: &str,
    extension: &str,
) -> Result<Vec<(String, Vec<u8>)>, StudioIoError> {
    let dir = root.join(subdir);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut results = Vec::new();
    walk_recursive(&dir, subdir, extension, &mut results)?;
    results.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(results)
}

fn walk_recursive(
    disk_dir: &Path,
    logical_prefix: &str,
    extension: &str,
    results: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), StudioIoError> {
    for entry in std::fs::read_dir(disk_dir)? {
        let entry = entry?;
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let child_logical = format!("{logical_prefix}/{file_name}");
        let path = entry.path();
        if path.is_dir() {
            walk_recursive(&path, &child_logical, extension, results)?;
        } else if file_name.to_lowercase().ends_with(extension) {
            let bytes = std::fs::read(&path)?;
            results.push((child_logical, bytes));
        }
    }
    Ok(())
}

fn write_category_dir(
    root: &Path,
    subdir: &str,
    files: &[(String, Vec<u8>)],
) -> Result<(), StudioIoError> {
    let target_dir = root.join(subdir);
    std::fs::create_dir_all(&target_dir)?;
    for (relative_path, bytes) in files {
        let full_path = root.join(relative_path);
        if let Some(parent) = full_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(full_path, bytes)?;
    }
    Ok(())
}

fn prune_removed_files(
    dir: &Path,
    extension: &str,
    root: &Path,
    expected_files: &[(String, Vec<u8>)],
) -> Result<(), StudioIoError> {
    if !dir.is_dir() {
        return Ok(());
    }
    let expected: std::collections::BTreeSet<PathBuf> = expected_files
        .iter()
        .map(|(rel, _)| root.join(rel))
        .collect();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.to_lowercase().ends_with(extension))
            && !expected.contains(&path)
        {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn order_blocks_by_manifest(project: &mut ModProject) {
    if project.manifest.block_order.is_empty() {
        return;
    }
    let order_map: BTreeMap<String, usize> = project
        .manifest
        .block_order
        .iter()
        .enumerate()
        .map(|(i, name)| (name.clone(), i))
        .collect();
    project
        .blocks
        .sort_by_key(|block| order_map.get(&block.name).copied().unwrap_or(usize::MAX));
}

fn sanitize_asset_stem(raw: &str) -> String {
    let filtered: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if filtered.is_empty() {
        "custom_mesh".to_string()
    } else {
        filtered
    }
}

fn script_stem_from_path(relative_path: &str, suffix: &str) -> String {
    let normalized = relative_path.replace('\\', "/");
    let trimmed = normalized
        .strip_prefix("scripts/")
        .or_else(|| normalized.strip_prefix("wasm/"))
        .or_else(|| normalized.strip_prefix("ecs/"))
        .unwrap_or(&normalized);
    trimmed.strip_suffix(suffix).unwrap_or(trimmed).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ValidationSeverity, validate_project};

    #[test]
    fn load_core_mod_and_roundtrip_vmod() {
        let core_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        let project = load_mod_directory(&core_dir).expect("carregar mods/core");
        assert_eq!(project.manifest.id, "core");
        assert!(project.blocks.len() >= 15);
        assert!(project.biomes.len() >= 5);
        assert!(!project.static_structures.is_empty());

        let issues = validate_project(&project);
        let errors: Vec<_> = issues
            .iter()
            .filter(|i| i.severity == ValidationSeverity::Error)
            .collect();
        assert!(errors.is_empty(), "erros em mods/core: {:?}", errors);

        let temp_vmod = std::env::temp_dir().join("vox_mod_studio_test_core.vmod");
        export_vmod_file(&project, &temp_vmod).expect("exportar .vmod");
        let reloaded = load_vmod_file(&temp_vmod).expect("reabrir .vmod");
        let _ = std::fs::remove_file(&temp_vmod);

        assert_eq!(reloaded.manifest.id, project.manifest.id);
        assert_eq!(reloaded.blocks.len(), project.blocks.len());
        assert_eq!(reloaded.biomes.len(), project.biomes.len());
        assert_eq!(
            reloaded.static_structures.len(),
            project.static_structures.len()
        );
        assert_eq!(reloaded.wfc_structures, project.wfc_structures);
        assert!(!project.wfc_structures.is_empty());
        assert_eq!(reloaded.textures.len(), project.textures.len());
        assert_eq!(reloaded.vmeshes.len(), project.vmeshes.len());
        assert!(project.worldgen_scripts.len() >= 2);
        assert_eq!(
            reloaded.worldgen_scripts.len(),
            project.worldgen_scripts.len()
        );
        assert_eq!(project.worldgen_graphs.len(), 8);
        assert_eq!(reloaded.worldgen_graphs, project.worldgen_graphs);
        assert!(project.ecs_scripts.iter().any(|s| s.name == "core"));
        assert_eq!(reloaded.ecs_scripts.len(), project.ecs_scripts.len());
        assert_eq!(
            reloaded
                .ecs_scripts
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            project
                .ecs_scripts
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            reloaded
                .manifest
                .worldgen
                .as_ref()
                .and_then(|w| w.pipeline.as_deref()),
            Some("core:CoreTopographicPipeline")
        );
    }

    #[test]
    fn vegetation_files_survive_folder_and_vmod_roundtrips() {
        let temp_dir = std::env::temp_dir().join(format!(
            "vox_mod_studio_vegetation_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let source_dir = temp_dir.join("source");
        let saved_dir = temp_dir.join("saved");
        let species_path = "vegetation/flores/rosa.json";
        let species = "{ \"name\": \"rosa\",\n  \"block\": \"rosa\", \"campo_futuro\": [1.50, 2] }\n";
        std::fs::create_dir_all(source_dir.join("vegetation/flores")).expect("criar vegetation/");
        std::fs::write(
            source_dir.join("mod.json"),
            serde_json::to_vec_pretty(&crate::model::ModManifest::default()).unwrap(),
        )
        .expect("gravar mod.json");
        std::fs::write(source_dir.join(species_path), species).expect("gravar espécie");

        let mut project = load_mod_directory(&source_dir).expect("carregar mod");
        let vmod_path = temp_dir.join("mod.vmod");
        export_vmod_file(&project, &vmod_path).expect("exportar .vmod");
        let mut reloaded = load_vmod_file(&vmod_path).expect("reabrir .vmod");
        save_mod_directory(&mut reloaded, &saved_dir).expect("salvar mod");
        save_mod_directory(&mut project, &source_dir).expect("salvar sobre a origem");

        for directory in [&source_dir, &saved_dir] {
            let content = std::fs::read_to_string(directory.join(species_path)).expect("ler espécie");
            assert_eq!(content, species);
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn ecs_script_reload_and_save_do_not_duplicate_paths() {
        let temp_dir = std::env::temp_dir().join(format!(
            "vox_mod_studio_ecs_reload_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(temp_dir.join("ecs")).expect("criar ecs/");
        std::fs::write(
            temp_dir.join("mod.json"),
            serde_json::to_vec_pretty(&crate::model::ModManifest::default()).unwrap(),
        )
        .expect("gravar mod.json");
        std::fs::write(temp_dir.join("ecs/torch.rs"), "pub fn marker() {}").expect("gravar torch.rs");

        let mut project = load_mod_directory(&temp_dir).expect("carregar mod");
        assert_eq!(project.ecs_scripts.len(), 1);
        assert_eq!(project.ecs_scripts[0].name, "torch");

        let updated = crate::ide_project::reload_scripts_from_disk(&mut project, &temp_dir)
            .expect("recarregar scripts");
        assert_eq!(updated, 0);
        assert_eq!(project.ecs_scripts.len(), 1);
        assert_eq!(project.ecs_scripts[0].name, "torch");

        save_mod_directory(&mut project, &temp_dir).expect("salvar mod");
        assert!(temp_dir.join("ecs/torch.rs").is_file());
        assert!(!temp_dir.join("ecs/ecs").exists());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn import_magicavoxel_torch_vox_produces_valid_vmesh() {
        let vox_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vox2vmesh/torch.vox");
        if !vox_path.exists() || locate_vox2vmesh_executable().is_none() {
            return;
        }
        let mesh = import_magicavoxel_vox(&vox_path, "torch_imported", 2, None)
            .expect("converter torch.vox");
        assert_eq!(mesh.logical_path, "meshes/torch_imported.vmesh");
        let header = parse_vmesh(&mesh.raw_bytes).expect("vmesh convertido").header;
        assert!(header.lod_count >= 1);
        assert!(header.triangle_count > 0);
    }
}
