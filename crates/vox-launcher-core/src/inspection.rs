use std::collections::BTreeMap;
use std::path::Path;

use vox_vpack::vmod::VmodEntryKind;

use crate::error::LauncherError;
use crate::library::{ModManifest, read_mod_file};

#[derive(Clone, Debug)]
pub struct ModInspection {
    pub manifest: ModManifest,
    pub manifest_text: String,
    pub groups: Vec<ContentGroup>,
}

#[derive(Clone, Debug)]
pub struct ContentGroup {
    pub kind: VmodEntryKind,
    pub label: &'static str,
    pub entries: Vec<ContentEntry>,
}

#[derive(Clone, Debug)]
pub struct ContentEntry {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub data: Option<Vec<u8>>,
}

pub fn inspect_mod(path: &Path) -> Result<ModInspection, LauncherError> {
    let file = read_mod_file(path).map_err(|reason| LauncherError::InvalidMod {
        path: path.to_path_buf(),
        reason,
    })?;
    let mut groups = BTreeMap::new();
    for entry in file.archive.entries {
        let kind = entry.kind;
        let name = Path::new(&entry.path)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| entry.path.clone());
        let size = entry.data.len() as u64;
        let data = (kind == VmodEntryKind::TexturePng).then_some(entry.data);
        groups
            .entry(kind as u32)
            .or_insert_with(|| ContentGroup {
                kind,
                label: content_label(kind),
                entries: Vec::new(),
            })
            .entries
            .push(ContentEntry {
                path: entry.path,
                name,
                size,
                data,
            });
    }
    Ok(ModInspection {
        manifest: file.manifest,
        manifest_text: file.manifest_text,
        groups: groups.into_values().collect(),
    })
}

fn content_label(kind: VmodEntryKind) -> &'static str {
    match kind {
        VmodEntryKind::Manifest => "Manifestos",
        VmodEntryKind::BlockJson => "Blocos",
        VmodEntryKind::OverrideJson => "Substituições",
        VmodEntryKind::BiomeJson => "Biomas",
        VmodEntryKind::EmitterJson => "Emissores",
        VmodEntryKind::MeshJson => "Malhas",
        VmodEntryKind::MeshVmesh => "Malhas compiladas",
        VmodEntryKind::TexturePng => "Texturas",
        VmodEntryKind::StructureJson => "Estruturas",
        VmodEntryKind::WasmModule => "Módulos WASM",
        VmodEntryKind::ScriptSource => "Scripts",
        VmodEntryKind::WorldgenSlang => "Shaders de geração de mundo",
        VmodEntryKind::WorldgenGraph => "Grafos de geração de mundo",
        VmodEntryKind::EcsWasmModule => "Módulos ECS",
        VmodEntryKind::EcsScriptSource => "Scripts ECS",
        VmodEntryKind::MobJson => "Criaturas",
        VmodEntryKind::MobRigJson => "Esqueletos de criaturas",
        VmodEntryKind::BlockbenchModel => "Modelos do Blockbench",
        VmodEntryKind::EcsComponentJson => "Componentes ECS",
        VmodEntryKind::EcsSystemJson => "Sistemas ECS",
        VmodEntryKind::FluidJson => "Fluidos",
        VmodEntryKind::VegetationJson => "Vegetação",
        VmodEntryKind::ParticleJson => "Partículas",
        VmodEntryKind::UiScreenJson => "Telas de interface",
        VmodEntryKind::UiStyleJson => "Estilos de interface",
        VmodEntryKind::UiPatchJson => "Patches de interface",
        VmodEntryKind::UiTexturePng => "Texturas de interface",
        VmodEntryKind::UiFont => "Fontes de interface",
        VmodEntryKind::OreJson => "Minérios",
        VmodEntryKind::SoundJson => "Sons",
        VmodEntryKind::AcousticMaterialJson => "Materiais acústicos",
        VmodEntryKind::SoundPatchJson => "Sons sintetizados",
        VmodEntryKind::AudioZoneJson => "Zonas de áudio",
        VmodEntryKind::SoundAssetOgg => "Amostras de áudio",
    }
}
