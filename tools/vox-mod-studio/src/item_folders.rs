use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::model::{ModManifest, ModProject};

const DEFAULT_FOLDER_NAME: &str = "Nova pasta";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FolderCollection {
    Blocks,
    Biomes,
    Structures,
    Mobs,
    Vegetation,
    Ores,
    Sounds,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct ItemFolders {
    items_by_folder: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ProjectFolders {
    #[serde(skip_serializing_if = "ItemFolders::is_empty")]
    blocks: ItemFolders,
    #[serde(skip_serializing_if = "ItemFolders::is_empty")]
    biomes: ItemFolders,
    #[serde(skip_serializing_if = "ItemFolders::is_empty")]
    structures: ItemFolders,
    #[serde(skip_serializing_if = "ItemFolders::is_empty")]
    mobs: ItemFolders,
    #[serde(skip_serializing_if = "ItemFolders::is_empty")]
    vegetation: ItemFolders,
    #[serde(skip_serializing_if = "ItemFolders::is_empty")]
    ores: ItemFolders,
    #[serde(skip_serializing_if = "ItemFolders::is_empty")]
    sounds: ItemFolders,
}

#[derive(Serialize, Deserialize)]
struct ManifestDocument {
    #[serde(flatten)]
    manifest: ModManifest,
    #[serde(default, skip_serializing_if = "ProjectFolders::is_empty")]
    studio_folders: ProjectFolders,
}

impl ItemFolders {
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.items_by_folder.keys().map(String::as_str)
    }

    pub(crate) fn folder_of(&self, item: &str) -> Option<&str> {
        self.items_by_folder
            .iter()
            .find(|(_, items)| items.contains(item))
            .map(|(folder, _)| folder.as_str())
    }

    pub(crate) fn assign(&mut self, item: &str, folder: Option<&str>) {
        for items in self.items_by_folder.values_mut() {
            items.remove(item);
        }
        if let Some(folder) = folder {
            self.items_by_folder
                .entry(folder.to_string())
                .or_default()
                .insert(item.to_string());
        }
    }

    pub(crate) fn create(&mut self, raw_name: &str) -> Result<String, String> {
        let name = self.available_name(raw_name, None)?;
        self.items_by_folder.insert(name.clone(), BTreeSet::new());
        Ok(name)
    }

    pub(crate) fn rename(&mut self, current: &str, raw_name: &str) -> Result<String, String> {
        let name = self.available_name(raw_name, Some(current))?;
        let items = self
            .items_by_folder
            .remove(current)
            .ok_or_else(|| format!("A pasta '{current}' não existe mais"))?;
        self.items_by_folder.insert(name.clone(), items);
        Ok(name)
    }

    pub(crate) fn remove(&mut self, folder: &str) {
        self.items_by_folder.remove(folder);
    }

    pub(crate) fn suggested_name(&self) -> String {
        std::iter::once(DEFAULT_FOLDER_NAME.to_string())
            .chain((2..).map(|number| format!("{DEFAULT_FOLDER_NAME} {number}")))
            .find(|name| !self.is_name_taken(name, None))
            .unwrap_or_default()
    }

    fn available_name(&self, raw_name: &str, current: Option<&str>) -> Result<String, String> {
        let name = raw_name.trim();
        if name.is_empty() {
            return Err("Digite um nome para a pasta".to_string());
        }
        if self.is_name_taken(name, current) {
            return Err(format!("Já existe uma pasta chamada '{name}'"));
        }
        Ok(name.to_string())
    }

    fn is_name_taken(&self, name: &str, ignored: Option<&str>) -> bool {
        self.names()
            .any(|folder| Some(folder) != ignored && folder.to_lowercase() == name.to_lowercase())
    }

    fn is_empty(&self) -> bool {
        self.items_by_folder.is_empty()
    }

    fn retain_items(&mut self, existing: &BTreeSet<String>) {
        for items in self.items_by_folder.values_mut() {
            items.retain(|item| existing.contains(item));
        }
    }
}

impl ProjectFolders {
    pub(crate) fn collection(&self, collection: FolderCollection) -> &ItemFolders {
        match collection {
            FolderCollection::Blocks => &self.blocks,
            FolderCollection::Biomes => &self.biomes,
            FolderCollection::Structures => &self.structures,
            FolderCollection::Mobs => &self.mobs,
            FolderCollection::Vegetation => &self.vegetation,
            FolderCollection::Ores => &self.ores,
            FolderCollection::Sounds => &self.sounds,
        }
    }

    pub(crate) fn collection_mut(&mut self, collection: FolderCollection) -> &mut ItemFolders {
        match collection {
            FolderCollection::Blocks => &mut self.blocks,
            FolderCollection::Biomes => &mut self.biomes,
            FolderCollection::Structures => &mut self.structures,
            FolderCollection::Mobs => &mut self.mobs,
            FolderCollection::Vegetation => &mut self.vegetation,
            FolderCollection::Ores => &mut self.ores,
            FolderCollection::Sounds => &mut self.sounds,
        }
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

pub(crate) fn collection_item_names(
    project: &ModProject,
    collection: FolderCollection,
) -> Vec<String> {
    match collection {
        FolderCollection::Blocks => project.blocks.iter().map(|block| block.name.clone()).collect(),
        FolderCollection::Biomes => project.biomes.iter().map(|biome| biome.name.clone()).collect(),
        FolderCollection::Structures => project
            .static_structures
            .iter()
            .map(|structure| &structure.name)
            .chain(project.procedural_structures.iter().map(|structure| &structure.name))
            .chain(project.wfc_structures.iter().map(|area| &area.name))
            .cloned()
            .collect(),
        FolderCollection::Mobs => project.mob_definitions.keys().cloned().collect(),
        FolderCollection::Vegetation => {
            project.vegetation.iter().map(|species| species.name().to_string()).collect()
        }
        FolderCollection::Ores => {
            project.ores.iter().map(|ore| ore.name().to_string()).collect()
        }
        FolderCollection::Sounds => {
            project.sounds.iter().map(|asset| asset.item_name().to_string()).collect()
        }
    }
}

pub(crate) fn parse_manifest_document(
    bytes: &[u8],
) -> Result<(ModManifest, ProjectFolders), serde_json::Error> {
    let document: ManifestDocument = serde_json::from_slice(bytes)?;
    Ok((document.manifest, document.studio_folders))
}

pub(crate) fn serialize_manifest_document(
    project: &ModProject,
) -> Result<Vec<u8>, serde_json::Error> {
    let mut studio_folders = project.folders.clone();
    for collection in [
        FolderCollection::Blocks,
        FolderCollection::Biomes,
        FolderCollection::Structures,
        FolderCollection::Mobs,
        FolderCollection::Vegetation,
        FolderCollection::Ores,
        FolderCollection::Sounds,
    ] {
        let existing = collection_item_names(project, collection).into_iter().collect();
        studio_folders.collection_mut(collection).retain_items(&existing);
    }
    serde_json::to_vec_pretty(&ManifestDocument {
        manifest: project.manifest.clone(),
        studio_folders,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_belongs_to_a_single_folder() {
        let mut folders = ItemFolders::default();
        folders.create("Madeiras").expect("criar pasta");
        folders.create("Pedras").expect("criar pasta");
        folders.assign("oak_log", Some("Madeiras"));
        folders.assign("oak_log", Some("Pedras"));
        assert_eq!(folders.folder_of("oak_log"), Some("Pedras"));
        folders.assign("oak_log", None);
        assert_eq!(folders.folder_of("oak_log"), None);
    }

    #[test]
    fn folder_names_are_unique_and_renaming_keeps_items() {
        let mut folders = ItemFolders::default();
        assert!(folders.create("  ").is_err());
        folders.create("Madeiras").expect("criar pasta");
        assert!(folders.create("madeiras").is_err());
        folders.assign("oak_log", Some("Madeiras"));
        folders.rename("Madeiras", "madeiras").expect("mudar caixa");
        assert_eq!(folders.folder_of("oak_log"), Some("madeiras"));
        assert_eq!(folders.suggested_name(), "Nova pasta");
        folders.create("Nova pasta").expect("criar pasta");
        assert_eq!(folders.suggested_name(), "Nova pasta 2");
    }

    #[test]
    fn folders_survive_directory_and_vmod_round_trip() {
        let mut project = ModProject::new_starter();
        let block_name = project.blocks[0].name.clone();
        let blocks = project.folders.collection_mut(FolderCollection::Blocks);
        blocks.create("Vazia").expect("criar pasta");
        blocks.assign(&block_name, Some("Solo"));
        blocks.assign("bloco_removido", Some("Solo"));

        let root = std::env::temp_dir().join(format!("vox_studio_folders_{}", std::process::id()));
        let archive = root.join("pastas.vmod");
        crate::io::save_mod_directory(&mut project, &root).expect("salvar pasta do mod");
        crate::io::export_vmod_file(&project, &archive).expect("exportar vmod");
        let reloaded = [
            crate::io::load_mod_directory(&root).expect("abrir pasta do mod"),
            crate::io::load_vmod_file(&archive).expect("abrir vmod"),
        ];
        std::fs::remove_dir_all(&root).expect("limpar pasta temporária");

        for loaded in reloaded {
            let blocks = loaded.folders.collection(FolderCollection::Blocks);
            assert_eq!(blocks.names().collect::<Vec<_>>(), ["Solo", "Vazia"]);
            assert_eq!(blocks.folder_of(&block_name), Some("Solo"));
            assert_eq!(blocks.folder_of("bloco_removido"), None);
            assert_eq!(loaded.manifest.id, project.manifest.id);
            assert_eq!(loaded.manifest.worldgen, project.manifest.worldgen);
        }
    }

    #[test]
    fn manifest_without_folders_keeps_its_format() {
        let project = ModProject::new_starter();
        let document = serialize_manifest_document(&project).expect("gravar manifesto");
        let plain = serde_json::to_vec_pretty(&project.manifest).expect("gravar manifesto");
        assert_eq!(document, plain);
    }
}
