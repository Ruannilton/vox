use std::collections::{HashMap, HashSet};
use std::time::Instant;

use tracing::info;

use crate::config::MAX_FRAMES_IN_FLIGHT;
use crate::voxel_engine::floor_div_i32;
use crate::voxel_mirror::VoxelEditRequest;
use crate::voxel_types::{
    CHUNK_SIZE, ChunkCoordinate, EDIT_RESULT_APPLIED, EDIT_RESULT_NOOP, EditChunkJob,
    MAX_EDIT_JOBS_PER_FLUSH, MAX_EDITS_PER_CHUNK_PER_FLUSH, MAX_EDITS_PER_FLUSH, pack_voxel_edit,
};

pub const EDIT_FLUSH_INTERVAL_MS: f64 = 100.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct EditRingCounts {
    pub job_count: u32,
    pub edit_count: u32,
    pub submitted_timeline_value: u64,
}

pub struct EditManager {
    pub queue: Vec<VoxelEditRequest>,
    pub lookup: HashMap<[i32; 3], usize>,
    pub pending: HashMap<ChunkCoordinate, Vec<VoxelEditRequest>>,
    pub last_flush: Instant,
    pub force_next_flush: bool,
    pub staged_jobs: Vec<EditChunkJob>,
    pub staged_edits: Vec<u32>,
    pub ring_counts: [EditRingCounts; MAX_FRAMES_IN_FLIGHT as usize],
    pub stats_applied: u64,
    pub stats_noop: u64,
    pub stats_rejected: u64,
    pub stats_deferred: u64,
}

impl Default for EditManager {
    fn default() -> Self {
        Self::new()
    }
}

impl EditManager {
    pub fn new() -> Self {
        Self {
            queue: Vec::new(),
            lookup: HashMap::new(),
            pending: HashMap::new(),
            last_flush: Instant::now(),
            force_next_flush: false,
            staged_jobs: Vec::new(),
            staged_edits: Vec::new(),
            ring_counts: [EditRingCounts::default(); MAX_FRAMES_IN_FLIGHT as usize],
            stats_applied: 0,
            stats_noop: 0,
            stats_rejected: 0,
            stats_deferred: 0,
        }
    }

    pub fn enqueue(&mut self, world_voxel: [i32; 3], block_id: u32) {
        if block_id > 65535 {
            return;
        }
        if let Some(&index) = self.lookup.get(&world_voxel) {
            self.queue[index].block_id = block_id;
            return;
        }
        let index = self.queue.len();
        self.queue.push(VoxelEditRequest {
            world_voxel,
            block_id,
        });
        self.lookup.insert(world_voxel, index);
    }

    pub fn defer_to_pending(&mut self, chunk: ChunkCoordinate, request: VoxelEditRequest) {
        let list = self.pending.entry(chunk).or_default();
        for existing in list.iter_mut() {
            if existing.world_voxel == request.world_voxel {
                existing.block_id = request.block_id;
                return;
            }
        }
        list.push(request);
    }

    pub fn flush_due(&self) -> bool {
        if self.force_next_flush {
            return !self.queue.is_empty() || !self.pending.is_empty();
        }
        if self.queue.is_empty() && self.pending.is_empty() {
            return false;
        }
        if EDIT_FLUSH_INTERVAL_MS <= 0.0 {
            return true;
        }
        self.last_flush.elapsed().as_secs_f64() * 1000.0 >= EDIT_FLUSH_INTERVAL_MS
    }

    pub fn write_ring(
        &mut self,
        frame_index: u32,
        frames_in_flight: u32,
        signal_value: u64,
        edit_jobs_ptr: *mut EditChunkJob,
        voxel_edits_ptr: *mut u32,
    ) -> u32 {
        let frame_slot = (frame_index % frames_in_flight) as usize;
        if self.ring_counts[frame_slot].edit_count > 0 || self.staged_edits.is_empty() {
            return 0;
        }
        let job_count = self.staged_jobs.len() as u32;
        let edit_count = self.staged_edits.len() as u32;
        let job_base = frame_slot * MAX_EDIT_JOBS_PER_FLUSH;
        let edit_base = frame_slot * MAX_EDITS_PER_FLUSH;

        for (index, &job) in self.staged_jobs.iter().enumerate() {
            let mut global_job = job;
            global_job.first_edit += edit_base as u32;
            unsafe {
                *edit_jobs_ptr.add(job_base + index) = global_job;
            }
        }
        for (index, &packed_edit) in self.staged_edits.iter().enumerate() {
            unsafe {
                *voxel_edits_ptr.add(edit_base + index) = packed_edit;
            }
        }
        self.ring_counts[frame_slot] = EditRingCounts {
            job_count,
            edit_count,
            submitted_timeline_value: signal_value,
        };
        self.staged_jobs.clear();
        self.staged_edits.clear();
        job_count
    }

    pub fn collect_feedback<F>(
        &mut self,
        frames_in_flight: u32,
        completed_graphics: u64,
        edit_results_ptr: *const u32,
        edit_jobs_ptr: *const EditChunkJob,
        voxel_edits_ptr: *const u32,
        mut on_rejected: F,
    ) where
        F: FnMut(u32, u32),
    {
        for slot_index in 0..frames_in_flight as usize {
            let previous = self.ring_counts[slot_index];
            if previous.edit_count == 0
                || previous.submitted_timeline_value == 0
                || completed_graphics < previous.submitted_timeline_value
            {
                continue;
            }
            let edit_base = slot_index * MAX_EDITS_PER_FLUSH;
            let job_base = slot_index * MAX_EDIT_JOBS_PER_FLUSH;
            let mut applied = 0u32;
            let mut noop = 0u32;
            let mut rejected = 0u32;
            for index in 0..previous.edit_count {
                let code = unsafe { *edit_results_ptr.add(edit_base + index as usize) };
                if code == EDIT_RESULT_APPLIED {
                    applied += 1;
                } else if code == EDIT_RESULT_NOOP {
                    noop += 1;
                } else {
                    rejected += 1;
                    let global_index = (edit_base as u32) + index;
                    for job_index in 0..previous.job_count as usize {
                        let candidate = unsafe { *edit_jobs_ptr.add(job_base + job_index) };
                        if global_index >= candidate.first_edit
                            && global_index < candidate.first_edit + candidate.edit_count
                        {
                            let packed_edit =
                                unsafe { *voxel_edits_ptr.add(edit_base + index as usize) };
                            on_rejected(candidate.storage_slot_index, packed_edit);
                            break;
                        }
                    }
                }
            }
            info!(
                "DEBUG EDIT feedback: {} edicoes ({} jobs) — applied={} noop={} rejected={}",
                previous.edit_count, previous.job_count, applied, noop, rejected
            );
            self.stats_applied += applied as u64;
            self.stats_noop += noop as u64;
            self.stats_rejected += rejected as u64;
            self.ring_counts[slot_index] = EditRingCounts::default();
        }
    }

    pub fn stage_flush<F, G>(
        &mut self,
        mut lookup_slot: F,
        mut on_staged_edit: G,
    ) -> HashSet<ChunkCoordinate>
    where
        F: FnMut(ChunkCoordinate) -> Option<u32>,
        G: FnMut(ChunkCoordinate, [i32; 3], u32),
    {
        self.staged_jobs.clear();
        self.staged_edits.clear();

        let ready_coords: Vec<ChunkCoordinate> = self
            .pending
            .keys()
            .copied()
            .filter(|&coord| lookup_slot(coord).is_some())
            .collect();
        for coord in ready_coords {
            if let Some(list) = self.pending.remove(&coord) {
                for request in list {
                    self.enqueue(request.world_voxel, request.block_id);
                }
            }
        }

        let current_queue = std::mem::take(&mut self.queue);
        self.lookup.clear();

        let mut buckets: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut total_staged = 0usize;
        let mut kept = Vec::new();
        let mut dirty_chunks = HashSet::new();

        for request in current_queue {
            let (chunk, voxel_index) = voxel_chunk_and_index(request.world_voxel);
            let Some(storage_slot_index) = lookup_slot(chunk) else {
                self.defer_to_pending(chunk, request);
                continue;
            };
            if total_staged >= MAX_EDITS_PER_FLUSH {
                kept.push(request);
                self.stats_deferred += 1;
                continue;
            }
            if !buckets.contains_key(&storage_slot_index)
                && buckets.len() >= MAX_EDIT_JOBS_PER_FLUSH
            {
                kept.push(request);
                self.stats_deferred += 1;
                continue;
            }
            let bucket = buckets.entry(storage_slot_index).or_default();
            if bucket.len() >= MAX_EDITS_PER_CHUNK_PER_FLUSH {
                kept.push(request);
                self.stats_deferred += 1;
                continue;
            }
            bucket.push(pack_voxel_edit(voxel_index, request.block_id));
            total_staged += 1;
            dirty_chunks.insert(chunk);
            on_staged_edit(chunk, request.world_voxel, request.block_id);
        }

        for (slot, bucket) in buckets {
            let first_edit = self.staged_edits.len() as u32;
            let edit_count = bucket.len() as u32;
            self.staged_jobs.push(EditChunkJob {
                storage_slot_index: slot,
                first_edit,
                edit_count,
                padding: 0,
            });
            self.staged_edits.extend_from_slice(&bucket);
        }

        for request in kept {
            self.enqueue(request.world_voxel, request.block_id);
        }

        if !self.staged_edits.is_empty() {
            info!(
                "DEBUG EDIT flush: {} jobs, {} edicoes staged",
                self.staged_jobs.len(),
                self.staged_edits.len()
            );
        }
        self.last_flush = Instant::now();
        self.force_next_flush = false;
        dirty_chunks
    }
}

// layout denso GPU: x | (z << 5) | (y << 10)
pub fn voxel_chunk_and_index(world_voxel: [i32; 3]) -> (ChunkCoordinate, u32) {
    let chunk = [
        floor_div_i32(world_voxel[0], CHUNK_SIZE),
        floor_div_i32(world_voxel[1], CHUNK_SIZE),
        floor_div_i32(world_voxel[2], CHUNK_SIZE),
    ];
    let local_x = (world_voxel[0] - chunk[0] * CHUNK_SIZE) as u32;
    let local_y = (world_voxel[1] - chunk[1] * CHUNK_SIZE) as u32;
    let local_z = (world_voxel[2] - chunk[2] * CHUNK_SIZE) as u32;
    let voxel_index = local_x | (local_z << 5) | (local_y << 10);
    (chunk, voxel_index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dense_voxel_chunk_and_index_and_pack() {
        let (chunk, index) = voxel_chunk_and_index([-1, 33, -32]);
        assert_eq!(chunk, [-1, 1, -1]);
        assert_eq!(index, 31 | (0 << 5) | (1 << 10));
        let packed = pack_voxel_edit(index, 7);
        assert_eq!(packed & 0x7FFF, index);
        assert_eq!(packed >> 16, 7);
    }
}
