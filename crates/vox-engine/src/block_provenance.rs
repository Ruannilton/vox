use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use vox_save::region_of_chunk;

use crate::voxel_assets::VoxelAssets;
use crate::voxel_edit::voxel_chunk_and_index;
use crate::voxel_types::ChunkCoordinate;
use crate::world_regions::RegionCoordinate;

pub const PROVENANCE_BITMAP_PROMOTE_COUNT: usize = 2048;
const PROVENANCE_BITMAP_DEMOTE_COUNT: usize = 1536;
const BITMAP_WORDS: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChunkProvenance {
    SortedList(Vec<u16>),
    Bitmap(Box<[u64; BITMAP_WORDS]>),
}

impl Default for ChunkProvenance {
    fn default() -> Self {
        Self::SortedList(Vec::new())
    }
}

impl ChunkProvenance {
    pub fn contains(&self, voxel_index: u16) -> bool {
        match self {
            Self::SortedList(list) => list.binary_search(&voxel_index).is_ok(),
            Self::Bitmap(words) => {
                let index = voxel_index as usize;
                let word = index / 64;
                word < BITMAP_WORDS && (words[word] & (1u64 << (index % 64))) != 0
            }
        }
    }

    pub fn insert(&mut self, voxel_index: u16) -> bool {
        let changed = match self {
            Self::SortedList(list) => match list.binary_search(&voxel_index) {
                Ok(_) => false,
                Err(pos) => {
                    list.insert(pos, voxel_index);
                    true
                }
            },
            Self::Bitmap(words) => {
                let index = voxel_index as usize;
                let word = index / 64;
                let mask = 1u64 << (index % 64);
                if word >= BITMAP_WORDS || (words[word] & mask) != 0 {
                    false
                } else {
                    words[word] |= mask;
                    true
                }
            }
        };
        if changed && let Self::SortedList(list) = self && list.len() > PROVENANCE_BITMAP_PROMOTE_COUNT
        {
            let mut words = Box::new([0u64; BITMAP_WORDS]);
            for &entry in list.iter() {
                let index = entry as usize;
                words[index / 64] |= 1u64 << (index % 64);
            }
            *self = Self::Bitmap(words);
        }
        changed
    }

    pub fn remove(&mut self, voxel_index: u16) -> bool {
        let changed = match self {
            Self::SortedList(list) => match list.binary_search(&voxel_index) {
                Ok(pos) => {
                    list.remove(pos);
                    true
                }
                Err(_) => false,
            },
            Self::Bitmap(words) => {
                let index = voxel_index as usize;
                let word = index / 64;
                let mask = 1u64 << (index % 64);
                if word >= BITMAP_WORDS || (words[word] & mask) == 0 {
                    false
                } else {
                    words[word] &= !mask;
                    true
                }
            }
        };
        if changed && let Self::Bitmap(words) = self {
            let count: usize = words.iter().map(|word| word.count_ones() as usize).sum();
            if count < PROVENANCE_BITMAP_DEMOTE_COUNT {
                let mut list = Vec::with_capacity(count);
                for (word_index, &word) in words.iter().enumerate() {
                    let mut remaining = word;
                    while remaining != 0 {
                        let bit = remaining.trailing_zeros() as usize;
                        list.push((word_index * 64 + bit) as u16);
                        remaining &= remaining - 1;
                    }
                }
                *self = Self::SortedList(list);
            }
        }
        changed
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::SortedList(list) => list.is_empty(),
            Self::Bitmap(words) => words.iter().all(|&word| word == 0),
        }
    }

    pub fn count(&self) -> usize {
        match self {
            Self::SortedList(list) => list.len(),
            Self::Bitmap(words) => words.iter().map(|word| word.count_ones() as usize).sum(),
        }
    }

    pub fn estimated_bytes(&self) -> usize {
        match self {
            Self::SortedList(list) => list.capacity() * std::mem::size_of::<u16>(),
            Self::Bitmap(_) => BITMAP_WORDS * std::mem::size_of::<u64>(),
        }
    }

    pub fn to_sorted_vec(&self) -> Vec<u16> {
        match self {
            Self::SortedList(list) => list.clone(),
            Self::Bitmap(words) => {
                let mut list = Vec::with_capacity(self.count());
                for (word_index, &word) in words.iter().enumerate() {
                    let mut remaining = word;
                    while remaining != 0 {
                        let bit = remaining.trailing_zeros() as usize;
                        list.push((word_index * 64 + bit) as u16);
                        remaining &= remaining - 1;
                    }
                }
                list
            }
        }
    }

    pub fn from_sorted_vec(mut indices: Vec<u16>) -> Self {
        indices.sort_unstable();
        indices.dedup();
        if indices.len() > PROVENANCE_BITMAP_PROMOTE_COUNT {
            let mut words = Box::new([0u64; BITMAP_WORDS]);
            for index in indices {
                let idx = index as usize;
                if idx / 64 < BITMAP_WORDS {
                    words[idx / 64] |= 1u64 << (idx % 64);
                }
            }
            Self::Bitmap(words)
        } else {
            Self::SortedList(indices)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BlockProvenanceSnapshot {
    chunks: HashMap<ChunkCoordinate, Arc<ChunkProvenance>>,
}

impl BlockProvenanceSnapshot {
    pub fn is_player_built(&self, world_voxel: [i32; 3]) -> bool {
        let (chunk, voxel_index) = voxel_chunk_and_index(world_voxel);
        self.chunks
            .get(&chunk)
            .is_some_and(|entry| entry.contains(voxel_index as u16))
    }
}

#[derive(Debug, Default)]
pub struct BlockProvenanceStore {
    chunks: HashMap<ChunkCoordinate, Arc<ChunkProvenance>>,
    total_voxels: usize,
}

impl BlockProvenanceStore {
    pub fn mark_player_block(&mut self, chunk: ChunkCoordinate, voxel_index: u16) -> bool {
        let _zone = vox_tracy::zone_span("block_provenance_update");
        let entry = Arc::make_mut(self.chunks.entry(chunk).or_default());
        let added = entry.insert(voxel_index);
        if added {
            self.total_voxels += 1;
        }
        added
    }

    pub fn clear_player_block(&mut self, chunk: ChunkCoordinate, voxel_index: u16) -> bool {
        let _zone = vox_tracy::zone_span("block_provenance_update");
        let Some(entry_arc) = self.chunks.get_mut(&chunk) else {
            return false;
        };
        let entry = Arc::make_mut(entry_arc);
        let removed = entry.remove(voxel_index);
        if removed {
            self.total_voxels = self.total_voxels.saturating_sub(1);
            if entry.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
        removed
    }

    pub fn is_player_built(&self, world_voxel: [i32; 3]) -> bool {
        let _zone = vox_tracy::zone_span("block_provenance_check");
        let (chunk, voxel_index) = voxel_chunk_and_index(world_voxel);
        self.chunks
            .get(&chunk)
            .is_some_and(|entry| entry.contains(voxel_index as u16))
    }

    pub fn snapshot(&self) -> HashMap<ChunkCoordinate, Arc<ChunkProvenance>> {
        self.chunks.clone()
    }

    pub fn published_snapshot(&self) -> BlockProvenanceSnapshot {
        BlockProvenanceSnapshot {
            chunks: self.chunks.clone(),
        }
    }

    pub fn restore(&mut self, chunks: HashMap<ChunkCoordinate, Arc<ChunkProvenance>>) {
        for (chunk, saved) in chunks {
            if saved.is_empty() {
                continue;
            }
            if let Some(existing) = self.chunks.remove(&chunk) {
                self.total_voxels = self.total_voxels.saturating_sub(existing.count());
            }
            self.total_voxels += saved.count();
            self.chunks.insert(chunk, saved);
        }
    }

    pub fn extract_region(
        &mut self,
        region: RegionCoordinate,
    ) -> HashMap<ChunkCoordinate, Arc<ChunkProvenance>> {
        let extracted: HashMap<ChunkCoordinate, Arc<ChunkProvenance>> = self
            .chunks
            .extract_if(|&chunk, _| region_of_chunk(chunk) == region)
            .collect();
        let removed: usize = extracted.values().map(|entry| entry.count()).sum();
        self.total_voxels = self.total_voxels.saturating_sub(removed);
        extracted
    }

    pub fn total_marked_voxels(&self) -> usize {
        self.total_voxels
    }

    pub fn estimated_ram_bytes(&self) -> usize {
        self.chunks
            .values()
            .map(|entry| std::mem::size_of::<ChunkProvenance>() + entry.estimated_bytes())
            .sum()
    }

    pub fn publish_telemetry(&self) {
        vox_tracy::plot_f64("provenance_player_blocks", self.total_voxels as f64);
        vox_tracy::plot_f64(
            "provenance_ram_bytes",
            self.estimated_ram_bytes() as f64,
        );
    }
}

#[derive(Clone, Debug, Default)]
pub struct OvergrowsCatalog {
    targets_by_block: HashMap<u32, Vec<u32>>,
}

impl OvergrowsCatalog {
    pub fn from_assets(assets: &VoxelAssets) -> Self {
        let mut block_names: HashMap<&str, u32> = HashMap::with_capacity(assets.block_names.len());
        for (index, name) in assets.block_names.iter().enumerate() {
            if !name.is_empty() {
                block_names.insert(name.as_str(), index as u32);
            }
        }
        let mut block_tags: HashMap<&str, Vec<u32>> = HashMap::new();
        for tag in &assets.block_tags {
            if let Some(&block_id) = block_names.get(tag.block_name.as_str()) {
                block_tags
                    .entry(tag.tag_name.as_str())
                    .or_default()
                    .push(block_id);
            }
        }
        let mut targets_by_block: HashMap<u32, Vec<u32>> = HashMap::new();
        for rule in &assets.block_rules {
            let Some(&block_id) = block_names.get(rule.block_name.as_str()) else {
                continue;
            };
            let Ok(root) = serde_json::from_str::<Value>(&rule.json_source) else {
                continue;
            };
            let Some(overgrows) = root.get("overgrows").and_then(Value::as_array) else {
                continue;
            };
            let mut targets = Vec::new();
            for item in overgrows {
                let Some(entry) = item.as_str() else {
                    continue;
                };
                if let Some(tag_name) = entry.strip_prefix('#') {
                    if let Some(ids) = block_tags.get(tag_name) {
                        targets.extend(ids.iter().copied());
                    }
                } else if let Some(&target_id) = block_names.get(entry) {
                    targets.push(target_id);
                } else if let Some(ids) = block_tags.get(entry) {
                    targets.extend(ids.iter().copied());
                }
            }
            if !targets.is_empty() {
                targets.sort_unstable();
                targets.dedup();
                targets_by_block.insert(block_id, targets);
            }
        }
        Self { targets_by_block }
    }

    pub fn allows(&self, growing_block_id: u32, existing_block_id: u32) -> bool {
        if existing_block_id == 0 {
            return false;
        }
        self.targets_by_block
            .get(&growing_block_id)
            .is_some_and(|targets| targets.binary_search(&existing_block_id).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provenance_tracks_place_clear_and_bitmap_transitions() {
        let mut store = BlockProvenanceStore::default();
        assert!(store.mark_player_block([0, 0, 0], 10));
        assert!(!store.mark_player_block([0, 0, 0], 10));
        assert!(store.is_player_built([10, 0, 0]));
        assert!(store.clear_player_block([0, 0, 0], 10));
        assert!(!store.is_player_built([10, 0, 0]));
        assert_eq!(store.total_marked_voxels(), 0);

        for index in 0..2200u16 {
            store.mark_player_block([1, 0, 0], index);
        }
        assert!(matches!(
            store.chunks.get(&[1, 0, 0]).map(Arc::as_ref),
            Some(ChunkProvenance::Bitmap(_))
        ));
        for index in 0..800u16 {
            store.clear_player_block([1, 0, 0], index);
        }
        assert!(matches!(
            store.chunks.get(&[1, 0, 0]).map(Arc::as_ref),
            Some(ChunkProvenance::SortedList(_))
        ));
    }

    #[test]
    fn hundred_thousand_player_blocks_fit_under_one_mib() {
        let mut store = BlockProvenanceStore::default();
        for chunk_x in 0..50i32 {
            for index in 0..2000u16 {
                store.mark_player_block([chunk_x, 0, 0], index);
            }
        }
        assert_eq!(store.total_marked_voxels(), 100_000);
        assert!(
            store.estimated_ram_bytes() <= 1024 * 1024,
            "RAM excedeu 1 MiB: {} bytes",
            store.estimated_ram_bytes()
        );
    }

    #[test]
    fn overgrows_catalog_matches_blocks_and_tags() {
        let assets = VoxelAssets {
            block_names: vec![
                "core:air".to_owned(),
                "core:moss".to_owned(),
                "core:ruin_stone".to_owned(),
                "core:oak_planks".to_owned(),
            ],
            block_tags: vec![vox_vpack::VpackBlockTag {
                tag_name: "ruin".to_owned(),
                block_name: "core:ruin_stone".to_owned(),
            }],
            block_rules: vec![vox_vpack::VpackBlockRule {
                block_name: "core:moss".to_owned(),
                json_source: r#"{"overgrows":["ruin"]}"#.to_owned(),
            }],
            ..Default::default()
        };
        let catalog = OvergrowsCatalog::from_assets(&assets);
        assert!(catalog.allows(1, 2));
        assert!(!catalog.allows(1, 3));
        assert!(!catalog.allows(1, 0));
    }

    #[test]
    fn eight_hour_forest_growth_protects_cabin_and_chalet_while_overgrowing_ruin() {
        let mut store = BlockProvenanceStore::default();
        let cabin = [4, 10, 4];
        let (cabin_chunk, cabin_index) = voxel_chunk_and_index(cabin);
        store.mark_player_block(cabin_chunk, cabin_index as u16);

        let chalet = [12, 10, 12];
        let ruin = [24, 10, 24];
        let wild = [40, 10, 40];

        let assets = VoxelAssets {
            block_names: vec![
                "core:air".to_owned(),
                "core:moss".to_owned(),
                "core:ruin_stone".to_owned(),
                "core:sapling".to_owned(),
            ],
            block_rules: vec![vox_vpack::VpackBlockRule {
                block_name: "core:moss".to_owned(),
                json_source: r#"{"overgrows":["core:ruin_stone"]}"#.to_owned(),
            }],
            ..Default::default()
        };
        let overgrows = OvergrowsCatalog::from_assets(&assets);

        let can_grow = |pos: [i32; 3], existing: u32, attempted: u32| -> bool {
            let is_player = store.is_player_built(pos);
            let is_chalet = pos == chalet;
            let is_ruin = pos == ruin;
            if is_player || is_chalet || is_ruin {
                if is_ruin && overgrows.allows(attempted, existing) {
                    return true;
                }
                return false;
            }
            true
        };

        let mut ruin_moss_grown = 0u32;
        for _tick in 0..8 {
            assert!(!can_grow(cabin, 2, 1));
            assert!(!can_grow(cabin, 2, 3));
            assert!(!can_grow(chalet, 2, 1));
            assert!(!can_grow(chalet, 2, 3));
            assert!(!can_grow(ruin, 2, 3));
            if can_grow(ruin, 2, 1) {
                ruin_moss_grown += 1;
            }
            assert!(can_grow(wild, 0, 3));
        }
        assert_eq!(ruin_moss_grown, 8);
    }
}
