use std::collections::HashMap;
use std::sync::Arc;

use crate::voxel_types::ChunkCoordinate;

// indice denso GPU: x | (z << 5) | (y << 10)
#[derive(Clone, Debug, Default)]
pub(crate) struct ChunkEdits {
    voxels: HashMap<u16, u16>,
    orphans: HashMap<u16, u32>,
}

#[derive(Debug, Default)]
pub(crate) struct WorldEditStore {
    chunks: HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
    voxel_count: usize,
}

impl ChunkEdits {
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.voxels
            .iter()
            .map(|(&voxel_index, &block_id)| (voxel_index, block_id))
    }

    pub(crate) fn get(&self, voxel_index: u16) -> Option<u16> {
        self.voxels.get(&voxel_index).copied()
    }

    pub(crate) fn block(&self, voxel_index: u16) -> Option<u16> {
        self.voxels.get(&voxel_index).copied()
    }

    pub(crate) fn orphan(&self, voxel_index: u16) -> Option<u32> {
        self.orphans.get(&voxel_index).copied()
    }

    pub(crate) fn set(&mut self, voxel_index: u16, block_id: u16) -> bool {
        self.orphans.remove(&voxel_index);
        self.voxels.insert(voxel_index, block_id).is_none()
    }

    pub(crate) fn set_orphan(&mut self, voxel_index: u16, palette_index: u32) {
        self.voxels.insert(voxel_index, 0);
        self.orphans.insert(voxel_index, palette_index);
    }
}

impl WorldEditStore {
    pub(crate) fn from_chunks(chunks: HashMap<ChunkCoordinate, ChunkEdits>) -> Self {
        let voxel_count = chunks.values().map(|edits| edits.voxels.len()).sum();
        Self {
            chunks: chunks
                .into_iter()
                .map(|(coordinate, edits)| (coordinate, Arc::new(edits)))
                .collect(),
            voxel_count,
        }
    }

    pub(crate) fn snapshot(&self) -> HashMap<ChunkCoordinate, Arc<ChunkEdits>> {
        self.chunks.clone()
    }

    pub(crate) fn record(&mut self, chunk: ChunkCoordinate, voxel_index: u16, block_id: u16) {
        let edits = Arc::make_mut(self.chunks.entry(chunk).or_default());
        if edits.set(voxel_index, block_id) {
            self.voxel_count += 1;
        }
    }

    pub(crate) fn chunk(&self, coordinate: ChunkCoordinate) -> Option<&ChunkEdits> {
        self.chunks.get(&coordinate).map(Arc::as_ref)
    }

    pub(crate) fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    pub(crate) fn voxel_count(&self) -> usize {
        self.voxel_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_edits_record_and_overwrite_keep_counts() {
        let mut store = WorldEditStore::default();
        assert!(store.chunk([0, 0, 0]).is_none());

        store.record([0, 0, 0], 5, 7);
        store.record([0, 0, 0], 5, 0);
        store.record([0, 0, 0], 6, 3);
        store.record([-1, 2, -3], 32767, 9);

        assert_eq!(store.chunk_count(), 2);
        assert_eq!(store.voxel_count(), 3);
        let mut edits: Vec<(u16, u16)> = store.chunk([0, 0, 0]).unwrap().iter().collect();
        edits.sort_unstable();
        assert_eq!(edits, vec![(5, 0), (6, 3)]);
    }
}
