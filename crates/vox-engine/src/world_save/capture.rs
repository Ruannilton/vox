use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;

use crate::block_provenance::{BlockProvenanceStore, ChunkProvenance};
use crate::voxel_edit::{EditManager, UnconfirmedEdit, voxel_chunk_and_index};
use crate::voxel_multiblock::{MultiblockRegistry, SpawnedStructure};
use crate::voxel_types::ChunkCoordinate;
use crate::world_edits::{ChunkEdits, WorldEditStore};

#[derive(Clone, Debug, Default)]
pub(crate) struct VoxelCapture {
    pub(crate) chunks: HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
    pub(crate) player_blocks: HashMap<ChunkCoordinate, Arc<ChunkProvenance>>,
    pub(crate) spawned_structures: Vec<SpawnedStructure>,
}

pub(crate) fn collect_voxel_capture(
    world_edits: &WorldEditStore,
    edit: &Mutex<EditManager>,
    multiblock: &Mutex<MultiblockRegistry>,
    block_provenance: &BlockProvenanceStore,
) -> VoxelCapture {
    let _zone = vox_tracy::zone_span("save_capture_world");
    let mut chunks = world_edits.snapshot();
    let mut player_blocks = block_provenance.snapshot();
    let unconfirmed = edit.lock().unconfirmed_edits();
    for entry in &unconfirmed {
        if entry.cause == vox_mod_abi::EDIT_CAUSE_PLAYER && entry.block_id != 0 {
            Arc::make_mut(player_blocks.entry(entry.coordinate).or_default())
                .insert(entry.voxel_index);
        } else if let Some(chunk_provenance) = player_blocks.get_mut(&entry.coordinate) {
            let provenance = Arc::make_mut(chunk_provenance);
            provenance.remove(entry.voxel_index);
            if provenance.is_empty() {
                player_blocks.remove(&entry.coordinate);
            }
        }
    }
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
                cause: vox_mod_abi::EDIT_CAUSE_UNKNOWN,
            })
        })
        .collect();
    drop(registry);
    overlay_edits(&mut chunks, mutations);
    VoxelCapture {
        chunks,
        player_blocks,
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
