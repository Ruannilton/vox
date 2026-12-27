use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use tracing::warn;
use vox_save::{NamePalettes, RegionData, SaveError, SavedFluidRun, region_of_chunk};

use crate::voxel_edit::voxel_chunk_and_index;
use crate::voxel_fluid_worker::FluidCapture;
use crate::voxel_types::ChunkCoordinate;
use crate::world_regions::RegionCoordinate;
use crate::world_save::capture::VoxelCapture;
use crate::world_save::content::{
    ContentNames, PaletteBinding, decode_voxel_edits, encode_voxel_edits,
};
use crate::world_save::ecs_state::EcsRecords;
use crate::world_save::fluids::{FluidSections, encode_fluids, take_fluid_chunks};
use crate::world_save::living::{encode_living_records, take_living_records};

#[derive(Clone, Debug, Default)]
pub(crate) struct WorldContent {
    pub(crate) voxel: VoxelCapture,
    pub(crate) records: EcsRecords,
    pub(crate) fluids: Option<FluidCapture>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct PreservedRegion {
    data: RegionData,
    loaded_fluids: BTreeMap<ChunkCoordinate, Vec<SavedFluidRun>>,
}

impl WorldContent {
    pub(super) fn touched_regions(&self) -> BTreeSet<RegionCoordinate> {
        let anchors = self
            .voxel
            .spawned_structures
            .iter()
            .map(|structure| structure.anchor)
            .chain(self.records.structures.keys().map(|&(_, anchor)| anchor));
        let voxels = self
            .records
            .voxel_entities
            .iter()
            .map(|record| record.world_voxel);
        let mobs = self
            .records
            .mobs
            .iter()
            .map(|record| record.position.floor().as_ivec3().to_array());
        self.voxel
            .chunks
            .keys()
            .chain(self.voxel.player_blocks.keys())
            .chain(self.records.chunk_ticks.keys())
            .chain(self.fluids.iter().flat_map(BTreeMap::keys))
            .copied()
            .chain(
                anchors
                    .chain(voxels)
                    .chain(mobs)
                    .map(|world_voxel| voxel_chunk_and_index(world_voxel).0),
            )
            .map(region_of_chunk)
            .collect()
    }

    pub(super) fn fill_from(&mut self, older: WorldContent) {
        for (coordinate, saved) in older.voxel.chunks {
            let edits = self.voxel.chunks.entry(coordinate).or_default();
            Arc::make_mut(edits).fill_from(&saved);
        }
        for (coordinate, saved) in older.voxel.player_blocks {
            self.voxel.player_blocks.entry(coordinate).or_insert(saved);
        }
        let known_structures: HashSet<(u32, [i32; 3])> = self
            .voxel
            .spawned_structures
            .iter()
            .map(|structure| (structure.definition_index, structure.anchor))
            .collect();
        self.voxel.spawned_structures.extend(
            older.voxel.spawned_structures.into_iter().filter(|saved| {
                !known_structures.contains(&(saved.definition_index, saved.anchor))
            }),
        );
        let known_voxels: HashSet<[i32; 3]> = self
            .records
            .voxel_entities
            .iter()
            .map(|record| record.world_voxel)
            .collect();
        self.records.voxel_entities.extend(
            older
                .records
                .voxel_entities
                .into_iter()
                .filter(|saved| !known_voxels.contains(&saved.world_voxel)),
        );
        for (key, record) in older.records.structures {
            self.records.structures.entry(key).or_insert(record);
        }
        for (coordinate, tick) in older.records.chunk_ticks {
            self.records.chunk_ticks.entry(coordinate).or_insert(tick);
        }
        self.records.mobs.extend(older.records.mobs);
        if let Some(fluids) = &mut self.fluids {
            for (coordinate, runs) in older.fluids.unwrap_or_default() {
                fluids.entry(coordinate).or_insert(runs);
            }
        }
    }
}

pub(super) fn decode_region(
    region: RegionCoordinate,
    data: RegionData,
    bindings: &PaletteBinding,
) -> Result<(WorldContent, PreservedRegion), SaveError> {
    let mut regions = BTreeMap::from([(region, data)]);
    let edits = decode_voxel_edits(&regions, bindings)?;
    if edits.orphan_count > 0 {
        warn!(
            "Regiao {region:?}: {} blocos de conteudo ausente viram ar e continuam gravados",
            edits.orphan_count
        );
    }
    let mut chunk_ticks = BTreeMap::new();
    for data in regions.values_mut() {
        data.voxel_edits.clear();
        chunk_ticks.append(&mut data.chunk_ticks);
    }
    let mut player_blocks = HashMap::new();
    for data in regions.values_mut() {
        for (coordinate, indices) in std::mem::take(&mut data.player_blocks) {
            if !indices.is_empty() {
                player_blocks.insert(
                    coordinate,
                    Arc::new(crate::block_provenance::ChunkProvenance::from_sorted_vec(
                        indices,
                    )),
                );
            }
        }
    }
    let living = take_living_records(&mut regions, bindings, &edits.chunks);
    let mut fluids = take_fluid_chunks(&mut regions, &bindings.fluids);
    let content = WorldContent {
        voxel: VoxelCapture {
            chunks: edits.chunks,
            player_blocks,
            spawned_structures: living.spawned_structures,
        },
        records: EcsRecords {
            chunk_ticks,
            voxel_entities: living.voxel_entities,
            structures: living.structures,
            mobs: living.mobs,
        },
        fluids: Some(fluids.chunks),
    };
    let preserved = PreservedRegion {
        data: regions.remove(&region).unwrap_or_default(),
        loaded_fluids: fluids.loaded_sections.remove(&region).unwrap_or_default(),
    };
    Ok((content, preserved))
}

pub(super) fn encode_regions(
    content: WorldContent,
    preserved: BTreeMap<RegionCoordinate, PreservedRegion>,
    palettes: &mut NamePalettes,
    names: &ContentNames,
) -> BTreeMap<RegionCoordinate, RegionData> {
    let mut regions = BTreeMap::new();
    let mut loaded_fluids = FluidSections::new();
    for (region, preserved) in preserved {
        regions.insert(region, preserved.data);
        if !preserved.loaded_fluids.is_empty() {
            loaded_fluids.insert(region, preserved.loaded_fluids);
        }
    }
    let edits = encode_voxel_edits(&content.voxel.chunks, &mut palettes.blocks, &names.blocks);
    for (region, voxel_edits) in edits {
        regions.entry(region).or_default().voxel_edits = voxel_edits;
    }
    for (&coordinate, provenance) in &content.voxel.player_blocks {
        if !provenance.is_empty() {
            regions
                .entry(region_of_chunk(coordinate))
                .or_default()
                .player_blocks
                .insert(coordinate, provenance.to_sorted_vec());
        }
    }
    encode_living_records(
        &mut regions,
        palettes,
        names,
        &content.records,
        &content.voxel,
    );
    encode_fluids(
        &mut regions,
        &loaded_fluids,
        &mut palettes.fluids,
        &names.fluids,
        content.fluids,
    );
    for (chunk, tick) in content.records.chunk_ticks {
        regions
            .entry(region_of_chunk(chunk))
            .or_default()
            .chunk_ticks
            .insert(chunk, tick);
    }
    regions
}
