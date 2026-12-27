use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use tracing::warn;
use vox_save::{
    NamePalette, NamePalettes, RegionData, SaveError, SavedMod, SavedVoxelEdit, region_of_chunk,
};

use crate::mob::MobSpeciesCatalog;
use crate::voxel_assets::VoxelAssets;
use crate::voxel_types::ChunkCoordinate;
use crate::world_edits::ChunkEdits;

pub(super) type RegionEdits = BTreeMap<[i32; 3], BTreeMap<[i32; 3], Vec<SavedVoxelEdit>>>;

#[derive(Clone, Debug, Default)]
pub(crate) struct ContentNames {
    pub(crate) blocks: Vec<String>,
    pub(crate) mobs: Vec<String>,
    pub(crate) structures: Vec<String>,
    pub(crate) fluids: Vec<String>,
    pub(crate) mods: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct PaletteBinding {
    pub(super) blocks: Vec<Option<u32>>,
    pub(super) mobs: Vec<Option<u32>>,
    pub(super) structures: Vec<Option<u32>>,
    pub(super) fluids: Vec<Option<u32>>,
}

pub(super) struct DecodedEdits {
    pub(super) chunks: HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
    pub(super) orphan_count: usize,
}

impl ContentNames {
    pub(crate) fn from_assets(assets: &VoxelAssets) -> Self {
        Self {
            blocks: assets.block_names.clone(),
            mobs: MobSpeciesCatalog::from_assets(assets)
                .species()
                .iter()
                .map(|species| species.name.clone())
                .collect(),
            structures: assets.structure_names.clone(),
            fluids: assets.fluid_names.clone(),
            mods: assets
                .mods
                .iter()
                .map(|info| (info.mod_id.clone(), info.mod_version.clone()))
                .collect(),
        }
    }
}

impl PaletteBinding {
    pub(super) fn resolve(palettes: &NamePalettes, names: &ContentNames) -> Self {
        Self {
            blocks: bind_palette(&palettes.blocks, &names.blocks),
            mobs: bind_palette(&palettes.mobs, &names.mobs),
            structures: bind_palette(&palettes.structures, &names.structures),
            fluids: bind_palette(&palettes.fluids, &names.fluids),
        }
    }
}

pub(super) fn decode_voxel_edits(
    regions: &BTreeMap<[i32; 3], RegionData>,
    bindings: &PaletteBinding,
) -> Result<DecodedEdits, SaveError> {
    let mut chunks: HashMap<ChunkCoordinate, ChunkEdits> = HashMap::new();
    let mut orphan_count = 0;
    for region in regions.values() {
        for (&coordinate, edits) in &region.voxel_edits {
            let chunk = chunks.entry(coordinate).or_default();
            for edit in edits {
                let binding = bindings
                    .blocks
                    .get(edit.block as usize)
                    .ok_or(SaveError::BlockOutsidePalette { index: edit.block })?;
                match binding {
                    Some(block_id) => {
                        chunk.set(edit.voxel_index, *block_id as u16);
                    }
                    None => {
                        chunk.set_orphan(edit.voxel_index, edit.block);
                        orphan_count += 1;
                    }
                }
            }
        }
    }
    Ok(DecodedEdits {
        chunks: chunks
            .into_iter()
            .map(|(coordinate, edits)| (coordinate, Arc::new(edits)))
            .collect(),
        orphan_count,
    })
}

pub(super) fn encode_voxel_edits(
    chunks: &HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
    palette: &mut NamePalette,
    block_names: &[String],
) -> RegionEdits {
    let mut ordered: Vec<(&ChunkCoordinate, &Arc<ChunkEdits>)> = chunks.iter().collect();
    ordered.sort_unstable_by_key(|(coordinate, _)| **coordinate);
    let mut palette_indices: Vec<Option<u32>> = vec![None; block_names.len()];
    let mut unnamed_count = 0usize;
    let mut regions = RegionEdits::new();
    for (&coordinate, chunk) in ordered {
        let mut voxels: Vec<(u16, u16)> = chunk.iter().collect();
        voxels.sort_unstable();
        let mut saved = Vec::with_capacity(voxels.len());
        for (voxel_index, block_id) in voxels {
            if let Some(block) = chunk.orphan(voxel_index) {
                saved.push(SavedVoxelEdit { voxel_index, block });
                continue;
            }
            let Some(name) = block_names
                .get(block_id as usize)
                .filter(|name| !name.is_empty())
            else {
                unnamed_count += 1;
                continue;
            };
            let block = *palette_indices[block_id as usize]
                .get_or_insert_with(|| palette.index_of_or_insert(name));
            saved.push(SavedVoxelEdit { voxel_index, block });
        }
        if !saved.is_empty() {
            regions
                .entry(region_of_chunk(coordinate))
                .or_default()
                .insert(coordinate, saved);
        }
    }
    if unnamed_count > 0 {
        warn!("{unnamed_count} alteracoes usam blocos sem nome no pacote e nao foram gravadas");
    }
    regions
}

pub(super) fn merge_mods(previous: &[SavedMod], current: &[(String, String)]) -> Vec<SavedMod> {
    current
        .iter()
        .map(|(id, version)| SavedMod {
            id: id.clone(),
            version: version.clone(),
            payload_crc32: previous
                .iter()
                .find(|saved| &saved.id == id && &saved.version == version)
                .map_or(0, |saved| saved.payload_crc32),
        })
        .collect()
}

fn bind_palette(palette: &NamePalette, names: &[String]) -> Vec<Option<u32>> {
    let mut ids: HashMap<&str, u32> = HashMap::with_capacity(names.len());
    for (id, name) in names.iter().enumerate() {
        if !name.is_empty() {
            ids.entry(name.as_str()).or_insert(id as u32);
        }
    }
    palette
        .names()
        .iter()
        .map(|name| ids.get(name.as_str()).copied())
        .collect()
}
