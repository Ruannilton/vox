use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};

use tracing::info;

use crate::voxel_engine::floor_div_i32;
use crate::voxel_types::{CHUNK_SIZE, CHUNK_VOXEL_COUNT, ChunkCoordinate};

pub const MIRROR_HEIGHT_EMPTY: u16 = 0xFFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MirrorPageState {
    PendingReadback,
    Materialized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceReadbackReport {
    pub coord: ChunkCoordinate,
    pub solid_voxels: usize,
    pub air_voxels: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VoxelSample {
    pub block_id: u16,
    pub solid: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VoxelEditRequest {
    pub world_voxel: [i32; 3],
    pub block_id: u32,
    pub cause: u8,
}

pub struct MirrorChunkPage {
    pub coord: ChunkCoordinate,
    pub generation: u32,
    pub edit_seq: u32,
    pub state: MirrorPageState,
    pub ring_slot: i32,
    pub pending: Vec<VoxelEditRequest>,
    pub applied_log: Vec<VoxelEditRequest>,
    pub rejected_log: Vec<VoxelEditRequest>,
    pub solid: Box<[u32; CHUNK_VOXEL_COUNT / 32]>,
    pub ids: Box<[u16; CHUNK_VOXEL_COUNT]>,
    pub heights: Box<[u16; (CHUNK_SIZE as usize) * (CHUNK_SIZE as usize)]>,
    #[cfg(debug_assertions)]
    pub(crate) acquisition_count: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MirrorRingEntry {
    pub used: bool,
    pub coord: ChunkCoordinate,
    pub generation: u32,
}

pub struct MirrorManager {
    pub pool: Vec<MirrorChunkPage>,
    pub free_pages: Vec<u32>,
    pub pages: HashMap<ChunkCoordinate, usize>,
    pub ring: Vec<MirrorRingEntry>,
    pub stats_materialized_total: u64,
    pub stats_pages_live: usize,
    pub stats_pool_misses: u64,
    pub stats_ring_misses: u64,
    pub pending_retry_count: AtomicI32,
}

impl MirrorChunkPage {
    fn new_empty() -> Self {
        Self {
            coord: [0, 0, 0],
            generation: 0,
            edit_seq: 0,
            state: MirrorPageState::PendingReadback,
            ring_slot: -1,
            pending: Vec::new(),
            applied_log: Vec::new(),
            rejected_log: Vec::new(),
            solid: Box::new([0u32; CHUNK_VOXEL_COUNT / 32]),
            ids: Box::new([0u16; CHUNK_VOXEL_COUNT]),
            heights: Box::new([MIRROR_HEIGHT_EMPTY; (CHUNK_SIZE as usize) * (CHUNK_SIZE as usize)]),
            #[cfg(debug_assertions)]
            acquisition_count: 0,
        }
    }
}

impl MirrorManager {
    pub fn new(mirror_pages: u32, mirror_ring_slots: u32) -> Self {
        let mut pool = Vec::with_capacity(mirror_pages as usize);
        let mut free_pages = Vec::with_capacity(mirror_pages as usize);
        for index in 0..mirror_pages {
            pool.push(MirrorChunkPage::new_empty());
            free_pages.push(index);
        }
        Self {
            pool,
            free_pages,
            pages: HashMap::new(),
            ring: vec![MirrorRingEntry::default(); mirror_ring_slots as usize],
            stats_materialized_total: 0,
            stats_pages_live: 0,
            stats_pool_misses: 0,
            stats_ring_misses: 0,
            pending_retry_count: AtomicI32::new(0),
        }
    }

    pub fn acquire_page(&mut self, coord: ChunkCoordinate) -> Option<usize> {
        let Some(pool_index) = self.free_pages.pop() else {
            self.stats_pool_misses += 1;
            return None;
        };
        let page_index = pool_index as usize;
        let page = &mut self.pool[page_index];
        page.coord = coord;
        page.generation = page.generation.wrapping_add(1);
        page.edit_seq = 0;
        page.state = MirrorPageState::PendingReadback;
        page.ring_slot = -1;
        page.heights.fill(MIRROR_HEIGHT_EMPTY);
        page.pending.clear();
        page.applied_log.clear();
        page.rejected_log.clear();
        #[cfg(debug_assertions)]
        {
            page.acquisition_count += 1;
        }
        self.pages.insert(coord, page_index);
        self.stats_pages_live += 1;
        Some(page_index)
    }

    pub fn release_page(&mut self, coord: ChunkCoordinate) {
        let Some(page_index) = self.pages.remove(&coord) else {
            return;
        };
        let page = &mut self.pool[page_index];
        page.pending.clear();
        page.applied_log.clear();
        page.rejected_log.clear();
        page.ring_slot = -1;
        self.free_pages.push(page_index as u32);
        self.stats_pages_live = self.stats_pages_live.saturating_sub(1);
    }

    pub fn fill_empty(&mut self, page_index: usize, solid_table: &[bool]) {
        let page = &mut self.pool[page_index];
        page.ids.fill(0);
        page.solid.fill(0);
        page.heights.fill(MIRROR_HEIGHT_EMPTY);
        let pending = std::mem::take(&mut page.pending);
        for edit in pending {
            mirror_page_apply(page, edit.world_voxel, edit.block_id, solid_table);
            page.applied_log.push(edit);
        }
        page.state = MirrorPageState::Materialized;
        page.ring_slot = -1;
        page.edit_seq = page.edit_seq.wrapping_add(1);
        self.stats_materialized_total += 1;
    }

    pub fn try_reserve_ring(&mut self, coord: ChunkCoordinate, generation: u32) -> i32 {
        for (index, entry) in self.ring.iter_mut().enumerate() {
            if !entry.used {
                entry.used = true;
                entry.coord = coord;
                entry.generation = generation;
                return index as i32;
            }
        }
        self.stats_ring_misses += 1;
        -1
    }

    pub fn release_ring(&mut self, ring_slot: i32, coord: ChunkCoordinate, generation: u32) {
        if ring_slot < 0 {
            return;
        }
        if let Some(entry) = self.ring.get_mut(ring_slot as usize)
            && entry.used
            && entry.coord == coord
            && entry.generation == generation
        {
            entry.used = false;
        }
    }

    pub fn journal_apply(
        &mut self,
        chunk: ChunkCoordinate,
        world_voxel: [i32; 3],
        block_id: u32,
        solid_table: &[bool],
    ) {
        self.journal_apply_with_cause(
            chunk,
            world_voxel,
            block_id,
            vox_mod_abi::EDIT_CAUSE_UNKNOWN,
            solid_table,
        );
    }

    pub fn journal_apply_with_cause(
        &mut self,
        chunk: ChunkCoordinate,
        world_voxel: [i32; 3],
        block_id: u32,
        cause: u8,
        solid_table: &[bool],
    ) {
        let Some(&page_index) = self.pages.get(&chunk) else {
            return;
        };
        let page = &mut self.pool[page_index];
        if page.state == MirrorPageState::PendingReadback {
            for existing in &mut page.pending {
                if existing.world_voxel == world_voxel {
                    existing.block_id = block_id;
                    existing.cause = cause;
                    return;
                }
            }
            page.pending.push(VoxelEditRequest {
                world_voxel,
                block_id,
                cause,
            });
            return;
        }
        mirror_page_apply(page, world_voxel, block_id, solid_table);
        page.applied_log.push(VoxelEditRequest {
            world_voxel,
            block_id,
            cause,
        });
        page.edit_seq = page.edit_seq.wrapping_add(1);
    }

    pub fn materialize_from_ring(
        &mut self,
        coord: ChunkCoordinate,
        generation: u32,
        ring_slot: i32,
        active_generation_matches: bool,
        export_slice: &[u16],
        solid_table: &[bool],
    ) {
        if ring_slot < 0 || (ring_slot as usize) >= self.ring.len() {
            return;
        }
        let entry = self.ring[ring_slot as usize];
        let Some(&page_index) = self.pages.get(&coord) else {
            self.ring[ring_slot as usize].used = false;
            return;
        };
        let valid = entry.used
            && self.pool[page_index].ring_slot == ring_slot
            && entry.coord == coord
            && entry.generation == generation
            && active_generation_matches;
        if !valid {
            self.ring[ring_slot as usize].used = false;
            return;
        }

        let page = &mut self.pool[page_index];
        for (index, &block_id) in export_slice.iter().enumerate().take(CHUNK_VOXEL_COUNT) {
            page.ids[index] = block_id;
            let solid = block_is_solid_table(solid_table, block_id as u32);
            mirror_bit_write(page.solid.as_mut(), index as u32, solid);
        }

        for local_z in 0..CHUNK_SIZE as u32 {
            for local_x in 0..CHUNK_SIZE as u32 {
                let column = (local_x | (local_z << 5)) as usize;
                let column_base = (local_x << 10) | (local_z << 5);
                let mut top = MIRROR_HEIGHT_EMPTY;
                for local_y in (0..CHUNK_SIZE as u32).rev() {
                    if mirror_bit_test(page.solid.as_ref(), column_base | local_y) {
                        top = local_y as u16;
                        break;
                    }
                }
                page.heights[column] = top;
            }
        }

        if !page.rejected_log.is_empty() {
            let rejected_list = std::mem::take(&mut page.rejected_log);
            for rejected in rejected_list {
                if let Some(pos) = page.applied_log.iter().rposition(|item| *item == rejected) {
                    page.applied_log.remove(pos);
                }
            }
            let replayed: Vec<VoxelEditRequest> = page.applied_log.clone();
            for edit in replayed {
                mirror_page_apply(page, edit.world_voxel, edit.block_id, solid_table);
            }
        }

        let pending = std::mem::take(&mut page.pending);
        for edit in pending {
            mirror_page_apply(page, edit.world_voxel, edit.block_id, solid_table);
            page.applied_log.push(edit);
        }

        page.state = MirrorPageState::Materialized;
        page.ring_slot = -1;
        page.edit_seq = page.edit_seq.wrapping_add(1);
        self.stats_materialized_total += 1;
        self.ring[ring_slot as usize].used = false;
    }

    pub fn voxel_get(&self, world_voxel: [i32; 3]) -> Option<VoxelSample> {
        let (chunk, local) = mirror_chunk_and_local(world_voxel);
        let &page_index = self.pages.get(&chunk)?;
        let page = &self.pool[page_index];
        if page.state != MirrorPageState::Materialized {
            return None;
        }
        let index = mirror_index_from_local(local);
        Some(VoxelSample {
            block_id: page.ids[index as usize],
            solid: mirror_bit_test(page.solid.as_ref(), index),
        })
    }

    pub fn height_get(
        &self,
        chunk_coord: ChunkCoordinate,
        local_x: u32,
        local_z: u32,
    ) -> Option<u16> {
        let &page_index = self.pages.get(&chunk_coord)?;
        let page = &self.pool[page_index];
        if page.state != MirrorPageState::Materialized {
            return None;
        }
        Some(page.heights[(local_x | (local_z << 5)) as usize])
    }

    pub fn column_ground(&self, world_x: i32, world_z: i32, y_from: i32) -> Option<i32> {
        let mut current_y = y_from;
        loop {
            let chunk = [
                floor_div_i32(world_x, CHUNK_SIZE),
                floor_div_i32(current_y, CHUNK_SIZE),
                floor_div_i32(world_z, CHUNK_SIZE),
            ];
            let &page_index = self.pages.get(&chunk)?;
            let page = &self.pool[page_index];
            if page.state != MirrorPageState::Materialized {
                return None;
            }
            let local_x = (world_x - chunk[0] * CHUNK_SIZE) as u32;
            let local_z = (world_z - chunk[2] * CHUNK_SIZE) as u32;
            let local_y = current_y - chunk[1] * CHUNK_SIZE;
            let base = (local_x << 10) | (local_z << 5);
            for ly in (0..=local_y).rev() {
                if mirror_bit_test(page.solid.as_ref(), base | (ly as u32)) {
                    return Some(chunk[1] * CHUNK_SIZE + ly);
                }
            }
            current_y = chunk[1] * CHUNK_SIZE - 1;
        }
    }

    pub fn log_stats(&self, prefix: &str) {
        info!(
            "{} paginas vivas={} (pool {}), ring misses={}, pool misses={}, materializadas={}",
            prefix,
            self.stats_pages_live,
            self.pool.len(),
            self.stats_ring_misses,
            self.stats_pool_misses,
            self.stats_materialized_total
        );
    }

    pub fn set_pending_retry_count(&self, count: i32) {
        self.pending_retry_count.store(count, Ordering::Release);
    }

    pub fn validate_surface_chunk_readback(
        &self,
        solid_table: &[bool],
    ) -> Result<SurfaceReadbackReport, String> {
        for (&coord, &page_index) in &self.pages {
            let page = &self.pool[page_index];
            if page.state != MirrorPageState::Materialized {
                continue;
            }
            let solid_voxels: usize = page
                .solid
                .iter()
                .map(|word| word.count_ones() as usize)
                .sum();
            if solid_voxels == 0 || solid_voxels == CHUNK_VOXEL_COUNT {
                continue;
            }
            let air_voxels = CHUNK_VOXEL_COUNT - solid_voxels;
            for x in 0..CHUNK_SIZE as usize {
                for z in 0..CHUNK_SIZE as usize {
                    let mut expected_top = MIRROR_HEIGHT_EMPTY;
                    for y in 0..CHUNK_SIZE as usize {
                        let index = y | (z << 5) | (x << 10);
                        let block_id = page.ids[index] as usize;
                        let expected_solid = solid_table.get(block_id).copied().unwrap_or(false);
                        let actual_solid = mirror_bit_test(page.solid.as_ref(), index as u32);
                        if expected_solid != actual_solid {
                            return Err(format!(
                                "paridade solid divergente em {:?} local=({}, {}, {}): esperado={} atual={}",
                                coord, x, y, z, expected_solid, actual_solid
                            ));
                        }
                        if block_id != 0 {
                            expected_top = y as u16;
                        }
                    }
                    let column = x | (z << 5);
                    if page.heights[column] != expected_top {
                        return Err(format!(
                            "paridade heights divergente em {:?} col=({}, {}): esperado={} atual={}",
                            coord, x, z, expected_top, page.heights[column]
                        ));
                    }
                }
            }
            return Ok(SurfaceReadbackReport {
                coord,
                solid_voxels,
                air_voxels,
            });
        }
        Err("nenhum chunk de superficie materializado (com solidos e ar) disponivel".to_string())
    }
}

pub fn mirror_chunk_and_local(world_voxel: [i32; 3]) -> (ChunkCoordinate, [i32; 3]) {
    let chunk = [
        floor_div_i32(world_voxel[0], CHUNK_SIZE),
        floor_div_i32(world_voxel[1], CHUNK_SIZE),
        floor_div_i32(world_voxel[2], CHUNK_SIZE),
    ];
    let local = [
        world_voxel[0] - chunk[0] * CHUNK_SIZE,
        world_voxel[1] - chunk[1] * CHUNK_SIZE,
        world_voxel[2] - chunk[2] * CHUNK_SIZE,
    ];
    (chunk, local)
}

// layout y-contiguo: y | (z << 5) | (x << 10)
pub const fn mirror_index_from_local(local: [i32; 3]) -> u32 {
    (local[1] as u32) | ((local[2] as u32) << 5) | ((local[0] as u32) << 10)
}

pub fn mirror_bit_test(mask: &[u32], index: u32) -> bool {
    ((mask[(index >> 5) as usize] >> (index & 31)) & 1) != 0
}

pub fn mirror_bit_write(mask: &mut [u32], index: u32, value: bool) {
    let bit = 1u32 << (index & 31);
    if value {
        mask[(index >> 5) as usize] |= bit;
    } else {
        mask[(index >> 5) as usize] &= !bit;
    }
}

pub fn mirror_page_apply(
    page: &mut MirrorChunkPage,
    world_voxel: [i32; 3],
    block_id: u32,
    solid_table: &[bool],
) {
    let (_, local) = mirror_chunk_and_local(world_voxel);
    let index = mirror_index_from_local(local);
    page.ids[index as usize] = block_id as u16;
    let solid = block_is_solid_table(solid_table, block_id);
    mirror_bit_write(page.solid.as_mut(), index, solid);

    let column = ((local[0] as u32) | ((local[2] as u32) << 5)) as usize;
    if solid {
        if page.heights[column] == MIRROR_HEIGHT_EMPTY || (local[1] as u16) > page.heights[column] {
            page.heights[column] = local[1] as u16;
        }
    } else if page.heights[column] == local[1] as u16 {
        let mut new_top = MIRROR_HEIGHT_EMPTY;
        for ly in (0..local[1]).rev() {
            if mirror_bit_test(
                page.solid.as_ref(),
                mirror_index_from_local([local[0], ly, local[2]]),
            ) {
                new_top = ly as u16;
                break;
            }
        }
        page.heights[column] = new_top;
    }
}

fn block_is_solid_table(solid_table: &[bool], block_id: u32) -> bool {
    if block_id == 0 {
        return false;
    }
    solid_table.get(block_id as usize).copied().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mirror_layouts_and_height_updates() {
        assert_eq!(mirror_index_from_local([3, 7, 5]), 7 | (5 << 5) | (3 << 10));
        let solid_table = vec![false, true, true];
        let mut manager = MirrorManager::new(4, 4);
        let page_index = manager.acquire_page([0, 0, 0]).unwrap();
        manager.fill_empty(page_index, &solid_table);
        assert_eq!(
            manager.height_get([0, 0, 0], 4, 9),
            Some(MIRROR_HEIGHT_EMPTY)
        );

        manager.journal_apply([0, 0, 0], [4, 10, 9], 1, &solid_table);
        manager.journal_apply([0, 0, 0], [4, 20, 9], 1, &solid_table);
        assert_eq!(manager.height_get([0, 0, 0], 4, 9), Some(20));
        assert_eq!(
            manager.voxel_get([4, 20, 9]),
            Some(VoxelSample {
                block_id: 1,
                solid: true
            })
        );

        manager.journal_apply([0, 0, 0], [4, 20, 9], 0, &solid_table);
        assert_eq!(manager.height_get([0, 0, 0], 4, 9), Some(10));
    }

    #[test]
    fn test_validate_surface_chunk_readback_rejects_all_solid_and_validates_surface() {
        let mut mirror = MirrorManager::new(4, 2);
        let solid_table = [false, true];

        let subsurface_index = mirror.acquire_page([0, -1, 0]).unwrap();
        let sub_slot = mirror.try_reserve_ring([0, -1, 0], 1);
        mirror.pool[subsurface_index].ring_slot = sub_slot;
        let all_solid = vec![1u16; CHUNK_VOXEL_COUNT];
        mirror.materialize_from_ring([0, -1, 0], 1, sub_slot, true, &all_solid, &solid_table);
        assert!(
            mirror
                .validate_surface_chunk_readback(&solid_table)
                .is_err()
        );

        let surface_index = mirror.acquire_page([0, 0, 0]).unwrap();
        let surf_slot = mirror.try_reserve_ring([0, 0, 0], 1);
        mirror.pool[surface_index].ring_slot = surf_slot;
        let mut surface_voxels = vec![0u16; CHUNK_VOXEL_COUNT];
        for x in 0..32usize {
            for z in 0..32usize {
                for y in 0..10usize {
                    surface_voxels[x | (z << 5) | (y << 10)] = 1;
                }
            }
        }
        mirror.materialize_from_ring([0, 0, 0], 1, surf_slot, true, &surface_voxels, &solid_table);
        let report = mirror
            .validate_surface_chunk_readback(&solid_table)
            .expect("chunk de superficie valido");
        assert_eq!(report.coord, [0, 0, 0]);
        assert_eq!(report.solid_voxels, 32 * 32 * 10);
        assert_eq!(report.air_voxels, CHUNK_VOXEL_COUNT - 32 * 32 * 10);

        mirror.pool[surface_index].heights[0] = 0;
        assert!(
            mirror
                .validate_surface_chunk_readback(&solid_table)
                .is_err()
        );
    }
}
