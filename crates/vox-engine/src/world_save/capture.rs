use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;
use vox_save::region_of_chunk;

use crate::voxel_edit::{EditManager, UnconfirmedEdit, voxel_chunk_and_index};
use crate::voxel_fluid_worker::FluidCapture;
use crate::voxel_multiblock::{MultiblockRegistry, SpawnedStructure};
use crate::voxel_types::ChunkCoordinate;
use crate::world_edits::{ChunkEdits, WorldEditStore};
use crate::world_regions::{RegionCoordinate, RegionGate};

#[derive(Clone, Debug, Default)]
pub(crate) struct VoxelCapture {
    pub(crate) chunks: HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
    pub(crate) spawned_structures: Vec<SpawnedStructure>,
}

pub struct ReloadCapture {
    pub(crate) voxels: VoxelCapture,
    pub(crate) fluids: FluidCapture,
    pub(crate) region_gate: RegionGate,
}

impl ReloadCapture {
    pub(crate) fn into_regions(self) -> HashMap<RegionCoordinate, (VoxelCapture, FluidCapture)> {
        let mut regions: HashMap<RegionCoordinate, (VoxelCapture, FluidCapture)> = self
            .region_gate
            .open_regions()
            .map(|region| (region, Default::default()))
            .collect();
        for (chunk, edits) in self.voxels.chunks {
            let (voxels, _) = regions.entry(region_of_chunk(chunk)).or_default();
            voxels.chunks.insert(chunk, edits);
        }
        for structure in self.voxels.spawned_structures {
            let anchor_chunk = voxel_chunk_and_index(structure.anchor).0;
            let (voxels, _) = regions.entry(region_of_chunk(anchor_chunk)).or_default();
            voxels.spawned_structures.push(structure);
        }
        for (chunk, runs) in self.fluids {
            let (_, fluids) = regions.entry(region_of_chunk(chunk)).or_default();
            fluids.insert(chunk, runs);
        }
        regions
    }
}

pub(crate) fn collect_voxel_capture(
    world_edits: &WorldEditStore,
    edit: &Mutex<EditManager>,
    multiblock: &Mutex<MultiblockRegistry>,
) -> VoxelCapture {
    let _zone = vox_tracy::zone_span("save_capture_world");
    let mut chunks = world_edits.snapshot();
    let unconfirmed = edit.lock().unconfirmed_edits();
    overlay_edits(&mut chunks, unconfirmed);
    let registry = multiblock.lock();
    let spawned_structures = registry.spawned_structures();
    let mutations: Vec<UnconfirmedEdit> = registry
        .pending_chunk_mutations
        .iter()
        .flat_map(|(&coordinate, mutations)| {
            mutations.iter().map(move |mutation| UnconfirmedEdit {
                coordinate,
                voxel_index: voxel_chunk_and_index(mutation.world_voxel).1 as u16,
                block_id: mutation.block_id,
            })
        })
        .collect();
    drop(registry);
    overlay_edits(&mut chunks, mutations);
    VoxelCapture {
        chunks,
        spawned_structures,
    }
}

pub(super) fn overlay_edits(
    chunks: &mut HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
    edits: impl IntoIterator<Item = UnconfirmedEdit>,
) {
    for edit in edits {
        let chunk = chunks.entry(edit.coordinate).or_default();
        if edit.block_id == 0 && chunk.orphan(edit.voxel_index).is_some() {
            continue;
        }
        Arc::make_mut(chunk).set(edit.voxel_index, edit.block_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_capture_reopens_regions_and_keeps_every_edit() {
        let mut region_gate = RegionGate::for_saved_world(true);
        region_gate.open([0, 0, 0]);
        region_gate.open([5, 0, 0]);
        let edited_chunk = [-1, 0, 0];
        let capture = ReloadCapture {
            voxels: VoxelCapture {
                chunks: HashMap::from([(edited_chunk, Arc::new(ChunkEdits::default()))]),
                spawned_structures: Vec::new(),
            },
            fluids: FluidCapture::from([([1, 0, 0], Vec::new())]),
            region_gate,
        };
        let regions = capture.into_regions();
        assert_eq!(regions.len(), 3);
        assert!(regions.contains_key(&[5, 0, 0]));
        assert!(regions[&[-1, 0, 0]].0.chunks.contains_key(&edited_chunk));
        assert!(regions[&[0, 0, 0]].1.contains_key(&[1, 0, 0]));
    }
}
