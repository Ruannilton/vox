use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::io::{StudioIoError, block_documents, write_single_file};
use crate::model::ModProject;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiskCategory {
    Block,
    Biome,
    Structure,
    Mob,
    Script,
    WorldgenScript,
    WorldgenGraph,
    Vegetation,
    Ore,
    Sound,
    SoundAsset,
}

#[derive(Clone, Debug)]
struct DiskFile {
    category: DiskCategory,
    relative_path: String,
    disk_name: String,
    current_name: String,
}

#[derive(Clone, Debug)]
struct RenameSession {
    category: DiskCategory,
    item_index: usize,
    positions: Vec<usize>,
}

struct ItemFile {
    category: DiskCategory,
    name: String,
    relative_path: String,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DiskIndex {
    root: Option<PathBuf>,
    files: Vec<DiskFile>,
    rename_session: Option<RenameSession>,
}

impl DiskIndex {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: Some(root.to_path_buf()),
            files: Vec::new(),
            rename_session: None,
        }
    }

    pub(crate) fn record(&mut self, category: DiskCategory, relative_path: &str, name: &str) {
        self.files.push(DiskFile {
            category,
            relative_path: relative_path.to_string(),
            disk_name: name.to_string(),
            current_name: name.to_string(),
        });
    }

    pub(crate) fn forget(&mut self, relative_path: &str) {
        self.files
            .retain(|file| file.relative_path != relative_path);
        self.rename_session = None;
    }

    pub(crate) fn rename(
        &mut self,
        category: DiskCategory,
        item_index: usize,
        old_name: &str,
        new_name: &str,
    ) {
        let positions = match self.rename_session.take() {
            Some(session)
                if session.category == category
                    && session.item_index == item_index
                    && session
                        .positions
                        .iter()
                        .all(|&position| self.files[position].current_name == old_name) =>
            {
                session.positions
            }
            _ => self.positions_of(category, old_name),
        };
        for &position in &positions {
            self.files[position].current_name = new_name.to_string();
        }
        self.rename_session = Some(RenameSession {
            category,
            item_index,
            positions,
        });
    }

    pub(crate) fn discard_renames(&mut self, category: DiskCategory) {
        for file in &mut self.files {
            if file.category == category {
                file.current_name = file.disk_name.clone();
            }
        }
        self.rename_session = None;
    }

    fn positions_of(&self, category: DiskCategory, name: &str) -> Vec<usize> {
        self.files
            .iter()
            .enumerate()
            .filter(|(_, file)| file.category == category && file.current_name == name)
            .map(|(position, _)| position)
            .collect()
    }
}

pub(crate) fn write_item_files(project: &mut ModProject, root: &Path) -> Result<(), StudioIoError> {
    let items = item_files(project)?;
    let written: BTreeSet<String> = items
        .iter()
        .map(|item| item.relative_path.clone())
        .collect();
    let tracked: BTreeSet<String> = if project.disk_index.root.as_deref() == Some(root) {
        project
            .disk_index
            .files
            .iter()
            .map(|file| file.relative_path.clone())
            .collect()
    } else {
        BTreeSet::new()
    };
    let stale = rename_case_changes(root, tracked, &written)?;
    for item in &items {
        write_single_file(&root.join(&item.relative_path), &item.bytes)?;
    }
    for relative_path in stale {
        remove_if_present(&root.join(relative_path))?;
    }
    let mut disk_index = DiskIndex::new(root);
    for item in &items {
        disk_index.record(item.category, &item.relative_path, &item.name);
    }
    project.disk_index = disk_index;
    Ok(())
}

pub(crate) fn save_single_item(
    project: &mut ModProject,
    root: &Path,
    category: DiskCategory,
    name: &str,
) -> Result<(), StudioIoError> {
    let items: Vec<ItemFile> = item_files(project)?
        .into_iter()
        .filter(|item| item.category == category && item.name == name)
        .collect();
    let written: BTreeSet<String> = items
        .iter()
        .map(|item| item.relative_path.clone())
        .collect();
    if project.disk_index.root.as_deref() != Some(root) {
        for item in &items {
            write_single_file(&root.join(&item.relative_path), &item.bytes)?;
        }
        return Ok(());
    }

    let index = &mut project.disk_index;
    let previous: BTreeSet<String> = index
        .files
        .iter()
        .filter(|file| file.category == category && file.current_name == name)
        .map(|file| file.relative_path.clone())
        .collect();
    let touched: BTreeSet<&String> = previous.iter().chain(&written).collect();
    let mut shared = Vec::new();
    for (position, file) in index.files.iter().enumerate() {
        let is_saved_item = file.category == category && file.current_name == name;
        if !is_saved_item && touched.contains(&file.relative_path) {
            shared.push(position);
        }
    }
    let shared_documents = read_shared_documents(root, index, &shared)?;

    let stale = rename_case_changes(root, previous, &written)?;
    for item in &items {
        write_single_file(&root.join(&item.relative_path), &item.bytes)?;
    }
    for (position, bytes) in shared_documents {
        let relative_path = format!("blocks/{}.json", index.files[position].disk_name);
        if !written.contains(&relative_path) {
            write_single_file(&root.join(&relative_path), &bytes)?;
        }
        index.files[position].relative_path = relative_path;
    }
    let kept: BTreeSet<&str> = index
        .files
        .iter()
        .filter(|file| !(file.category == category && file.current_name == name))
        .map(|file| file.relative_path.as_str())
        .collect();
    for relative_path in &stale {
        if !kept.contains(relative_path.as_str()) {
            remove_if_present(&root.join(relative_path))?;
        }
    }
    index
        .files
        .retain(|file| !(file.category == category && file.current_name == name));
    for item in &items {
        index.record(item.category, &item.relative_path, &item.name);
    }
    index.rename_session = None;
    Ok(())
}

fn read_shared_documents(
    root: &Path,
    index: &DiskIndex,
    positions: &[usize],
) -> Result<BTreeMap<usize, Vec<u8>>, StudioIoError> {
    let mut documents = BTreeMap::new();
    for &position in positions {
        let file = &index.files[position];
        if file.category != DiskCategory::Block {
            continue;
        }
        let value: Value = serde_json::from_slice(&std::fs::read(root.join(&file.relative_path))?)?;
        let entries = block_documents(&value);
        if entries.len() < 2 {
            continue;
        }
        if let Some(entry) = entries.into_iter().find(|entry| {
            entry.get("name").and_then(Value::as_str) == Some(file.disk_name.as_str())
        }) {
            documents.insert(position, serde_json::to_vec_pretty(entry)?);
        }
    }
    Ok(documents)
}

fn item_files(project: &ModProject) -> Result<Vec<ItemFile>, StudioIoError> {
    let mut items: Vec<ItemFile> = Vec::new();
    let mut push = |category, name: &str, relative_path: String, bytes: Vec<u8>| {
        items.push(ItemFile {
            category,
            name: name.to_string(),
            relative_path,
            bytes,
        });
    };
    for block in &project.blocks {
        push(
            DiskCategory::Block,
            &block.name,
            format!("blocks/{}.json", block.name),
            serde_json::to_vec_pretty(&block.to_json_value())?,
        );
    }
    for biome in &project.biomes {
        push(
            DiskCategory::Biome,
            &biome.name,
            format!("biomes/{}.json", biome.name),
            serde_json::to_vec_pretty(&biome.to_json_value())?,
        );
    }
    let structures = project
        .static_structures
        .iter()
        .map(|structure| (&structure.name, structure.to_json_value()))
        .chain(
            project
                .procedural_structures
                .iter()
                .map(|structure| (&structure.name, structure.to_json_value())),
        )
        .chain(
            project
                .wfc_structures
                .iter()
                .map(|area| (&area.name, area.to_json_value())),
        );
    for (name, value) in structures {
        push(
            DiskCategory::Structure,
            name,
            format!("structures/{name}.json"),
            serde_json::to_vec_pretty(&value)?,
        );
    }
    for raw in &project.raw_other_structures {
        push(
            DiskCategory::Structure,
            &raw.relative_path,
            raw.relative_path.clone(),
            raw.content.as_bytes().to_vec(),
        );
    }
    for (name, json) in &project.mob_definitions {
        push(
            DiskCategory::Mob,
            name,
            format!("mobs/{name}.json"),
            json.as_bytes().to_vec(),
        );
    }
    for script in &project.scripts {
        if !script.source.is_empty() {
            push(
                DiskCategory::Script,
                &script.name,
                format!("scripts/{}.{}", script.name, script.language.extension()),
                script.source.as_bytes().to_vec(),
            );
        }
        if let Some(wasm_bytes) = &script.wasm_bytes {
            push(
                DiskCategory::Script,
                &script.name,
                format!("scripts/{}.wasm", script.name),
                wasm_bytes.clone(),
            );
        }
    }
    for script in &project.worldgen_scripts {
        if !script.source.is_empty() {
            push(
                DiskCategory::WorldgenScript,
                &script.name,
                format!("worldgen/{}.slang", script.name),
                script.source.as_bytes().to_vec(),
            );
        }
    }
    for graph in &project.worldgen_graphs {
        push(
            DiskCategory::WorldgenGraph,
            &graph.name,
            format!("worldgen/graphs/{}.vgraph.json", graph.name),
            serde_json::to_vec_pretty(&graph.document)?,
        );
    }
    for species in &project.vegetation {
        push(
            DiskCategory::Vegetation,
            species.name(),
            species.relative_path().to_string(),
            species.content().as_bytes().to_vec(),
        );
    }
    for ore in &project.ores {
        push(
            DiskCategory::Ore,
            ore.name(),
            ore.relative_path().to_string(),
            ore.content().as_bytes().to_vec(),
        );
    }
    for asset in &project.sounds {
        push(
            DiskCategory::Sound,
            asset.item_name(),
            asset.relative_path().to_string(),
            asset.content().as_bytes().to_vec(),
        );
    }
    for sample in &project.sound_samples {
        push(
            DiskCategory::SoundAsset,
            sample.name(),
            sample.relative_path.clone(),
            sample.data.to_vec(),
        );
    }
    let mut paths = BTreeSet::new();
    if let Some(item) = items
        .iter()
        .find(|item| !paths.insert(item.relative_path.to_lowercase()))
    {
        return Err(StudioIoError::Message(format!(
            "dois itens usam o arquivo '{}': renomeie um deles antes de salvar",
            item.relative_path
        )));
    }
    Ok(items)
}

fn rename_case_changes(
    root: &Path,
    tracked: BTreeSet<String>,
    written: &BTreeSet<String>,
) -> Result<Vec<String>, StudioIoError> {
    let mut stale = Vec::new();
    for relative_path in tracked {
        if written.contains(&relative_path) {
            continue;
        }
        let lowercase = relative_path.to_lowercase();
        match written.iter().find(|path| path.to_lowercase() == lowercase) {
            Some(target) if root.join(&relative_path).is_file() => {
                std::fs::rename(root.join(&relative_path), root.join(target))?;
            }
            Some(_) => {}
            None => stale.push(relative_path),
        }
    }
    Ok(stale)
}

fn remove_if_present(path: &Path) -> Result<(), StudioIoError> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};
    use vox_vpack::vmod::vmod_decode;

    use super::{DiskCategory, save_single_item};
    use crate::io::{export_vmod_file, load_mod_directory, load_vmod_file, save_mod_directory};
    use crate::model::{ModProject, ValidationSeverity, validate_project};
    use crate::vegetation_model::rename_vegetation;

    #[test]
    fn renaming_an_item_removes_its_previous_file() {
        let root = temporary_mod("rename", json!({ "id": "m", "name": "m", "version": "1" }));
        write(
            &root,
            "blocks/pedra.json",
            r#"{"name":"pedra","texture":"x"}"#,
        );
        write(
            &root,
            "blocks/nested/terra.json",
            r#"{"name":"terra","texture":"x"}"#,
        );
        let mut project = load_mod_directory(&root).expect("abrir");
        for (index, block) in project.blocks.iter_mut().enumerate() {
            let renamed = format!("{}_nova", block.name);
            project
                .disk_index
                .rename(DiskCategory::Block, index, &block.name, &renamed);
            block.name = renamed;
        }
        save_mod_directory(&mut project, &root).expect("salvar");
        assert!(!root.join("blocks/pedra.json").exists());
        assert!(!root.join("blocks/nested/terra.json").exists());
        assert_eq!(block_names(&root), ["pedra_nova", "terra_nova"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn saving_one_renamed_item_keeps_the_others_on_disk() {
        let root = temporary_mod("single", json!({ "id": "m", "name": "m", "version": "1" }));
        write(
            &root,
            "blocks/varios.json",
            r#"[{"name":"a","texture":"x"},{"name":"b","texture":"x"}]"#,
        );
        write(&root, "blocks/c.json", r#"{"name":"c","texture":"x"}"#);
        let mut project = load_mod_directory(&root).expect("abrir lista de blocos");
        for (index, new_name) in [(0, "a2"), (2, "c2")] {
            let position = project
                .blocks
                .iter()
                .position(|block| block.name == ["a", "b", "c"][index])
                .expect("bloco");
            let old_name = std::mem::replace(&mut project.blocks[position].name, new_name.into());
            project
                .disk_index
                .rename(DiskCategory::Block, position, &old_name, new_name);
        }
        save_single_item(&mut project, &root, DiskCategory::Block, "a2").expect("salvar a2");
        assert_eq!(block_names(&root), ["a2", "b", "c"]);
        assert!(!root.join("blocks/varios.json").exists());
        save_single_item(&mut project, &root, DiskCategory::Block, "c2").expect("salvar c2");
        assert_eq!(block_names(&root), ["a2", "b", "c2"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn renaming_a_species_replaces_its_file_in_the_same_folder() {
        let root = temporary_mod("species", json!({ "id": "m", "name": "m", "version": "1" }));
        write(&root, "vegetation/flores/rosa.json", r#"{"name":"rosa","block":"x"}"#);
        write(&root, "vegetation/lirio.json", r#"{"name":"lirio","block":"x"}"#);
        let mut project = load_mod_directory(&root).expect("abrir");
        let index = project
            .vegetation
            .iter()
            .position(|species| species.name() == "rosa")
            .expect("rosa");
        rename_vegetation(&mut project, index, "dalia").expect("renomear");
        project
            .disk_index
            .rename(DiskCategory::Vegetation, index, "rosa", "dalia");
        save_single_item(&mut project, &root, DiskCategory::Vegetation, "dalia").expect("salvar");
        assert!(!root.join("vegetation/flores/rosa.json").exists());
        assert!(root.join("vegetation/flores/dalia.json").is_file());
        project.vegetation.retain(|species| species.name() != "lirio");
        save_mod_directory(&mut project, &root).expect("salvar tudo");
        assert!(!root.join("vegetation/lirio.json").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn two_items_with_one_name_are_not_overwritten() {
        let root = temporary_mod(
            "duplicate",
            json!({ "id": "m", "name": "m", "version": "1" }),
        );
        write(&root, "blocks/a.json", r#"{"name":"a","texture":"x"}"#);
        write(&root, "blocks/b.json", r#"{"name":"b","texture":"x"}"#);
        let mut project = load_mod_directory(&root).expect("abrir");
        project.blocks[1].name = "a".into();
        assert!(save_mod_directory(&mut project, &root).is_err());
        assert_eq!(block_names(&root), ["a", "b"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn export_keeps_files_the_studio_does_not_edit() {
        let root = temporary_mod("export", json!({ "id": "m", "name": "m", "version": "1" }));
        write(&root, "fluids/lama.json", r#"{"name":"lama"}"#);
        write(&root, "scripts/comum.h", "int x;");
        write(&root, "wasm/pronto.wasm", "\0asm");
        write(
            &root,
            "structures/arvore.json",
            r#"{"name":"arvore","kind":"static","size":[1,1,1],"voxels":[],
                "random_tickers":[{"ticker":"vox:x"}],"tags":["t"],"components":{"m:c":{"v":1}}}"#,
        );
        let mut project = load_mod_directory(&root).expect("abrir");
        let package = root.join("saida.vmod");
        export_vmod_file(&project, &package).expect("exportar");
        let mut reopened = load_vmod_file(&package).expect("reabrir");
        export_vmod_file(&reopened, &package).expect("reexportar");
        let archive = vmod_decode(&std::fs::read(&package).expect("ler")).expect("decodificar");
        for path in ["fluids/lama.json", "scripts/comum.h", "wasm/pronto.wasm"] {
            assert!(
                archive.entries.iter().any(|entry| entry.path == path),
                "{path}"
            );
        }
        let copy = root.join("copia");
        save_mod_directory(&mut reopened, &copy).expect("salvar cópia");
        save_mod_directory(&mut project, &root).expect("salvar origem");
        for directory in [&copy, &root] {
            let structure = read_json(&directory.join("structures/arvore.json"));
            assert_eq!(structure["random_tickers"], json!([{ "ticker": "vox:x" }]));
            assert_eq!(structure["tags"], json!(["t"]));
            assert_eq!(structure["components"], json!({ "m:c": { "v": 1 } }));
            assert!(directory.join("fluids/lama.json").is_file());
            assert!(directory.join("wasm/pronto.wasm").is_file());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dependency_textures_are_found() {
        let parent = temporary_directory("dependencies");
        let dependency = parent.join("base");
        let root = parent.join("addon");
        std::fs::create_dir_all(dependency.join("textures")).expect("textures");
        let pixel = ModProject::new_starter().textures["pedra"]
            .png_bytes
            .clone();
        std::fs::write(dependency.join("textures/pedra.png"), pixel).expect("png");
        write(
            &root,
            "mod.json",
            r#"{"id":"addon","name":"a","version":"1","dependencies":["base","ausente"]}"#,
        );
        write(
            &root,
            "blocks/a.json",
            r#"{"name":"a","texture":"base:pedra"}"#,
        );
        write(
            &root,
            "blocks/b.json",
            r#"{"name":"b","texture":"ausente:pedra"}"#,
        );
        write(
            &root,
            "blocks/c.json",
            r#"{"name":"c","texture":"base:nada"}"#,
        );
        let project = load_mod_directory(&root).expect("abrir");
        let severity: BTreeMap<String, ValidationSeverity> = validate_project(&project)
            .into_iter()
            .map(|issue| (issue.scope, issue.severity))
            .collect();
        assert!(!severity.contains_key("block:a"));
        assert_eq!(severity["block:b"], ValidationSeverity::Warning);
        assert_eq!(severity["block:c"], ValidationSeverity::Error);
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn saving_core_keeps_every_field_of_every_file() {
        let core = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        let mut project = load_mod_directory(&core).expect("mods/core");
        let copy = temporary_directory("core");
        save_mod_directory(&mut project, &copy).expect("salvar");
        let mut lost = Vec::new();
        for directory in [
            "blocks",
            "biomes",
            "structures",
            "fluids",
            "vegetation",
            "mobs",
            "sounds",
        ] {
            let mut pending = vec![core.join(directory)];
            while let Some(path) = pending.pop() {
                if path.is_dir() {
                    pending.extend(
                        std::fs::read_dir(&path)
                            .expect("listar")
                            .map(|entry| entry.expect("entrada").path()),
                    );
                    continue;
                }
                if path.extension().is_none_or(|extension| extension != "json") {
                    continue;
                }
                let relative = path.strip_prefix(&core).expect("relativo");
                if !copy.join(relative).is_file() {
                    lost.push(format!("{}: arquivo", relative.display()));
                    continue;
                }
                let Value::Object(original) = read_json(&path) else {
                    continue;
                };
                let saved = read_json(&copy.join(relative));
                for (key, value) in &original {
                    let is_empty = value.as_array().is_some_and(Vec::is_empty)
                        || value.as_object().is_some_and(serde_json::Map::is_empty);
                    if !is_empty && saved.get(key).is_none() {
                        lost.push(format!("{}: {key}={value}", relative.display()));
                    }
                }
            }
        }
        assert!(lost.is_empty(), "{lost:#?}");
        let _ = std::fs::remove_dir_all(&copy);
    }

    fn temporary_directory(label: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("vox_studio_disk_{label}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("criar pasta temporária");
        path
    }

    fn temporary_mod(label: &str, manifest: Value) -> PathBuf {
        let root = temporary_directory(label);
        write(&root, "mod.json", &manifest.to_string());
        root
    }

    fn write(root: &Path, relative_path: &str, content: &str) {
        let path = root.join(relative_path);
        std::fs::create_dir_all(path.parent().expect("pasta")).expect("criar pasta");
        std::fs::write(path, content).expect("gravar");
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(path).expect("ler")).expect("json")
    }

    fn block_names(root: &Path) -> Vec<String> {
        let mut names: Vec<String> = load_mod_directory(root)
            .expect("reabrir")
            .blocks
            .into_iter()
            .map(|block| block.name)
            .collect();
        names.sort();
        names
    }
}
