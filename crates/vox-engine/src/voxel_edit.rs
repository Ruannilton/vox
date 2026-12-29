use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use tracing::info;

use crate::config::MAX_FRAMES_IN_FLIGHT;
use crate::voxel_engine::floor_div_i32;
use crate::voxel_mirror::VoxelEditRequest;
use crate::voxel_types::{
    CHUNK_SIZE, ChunkCoordinate, EDIT_RESULT_APPLIED, EDIT_RESULT_CODE_MASK,
    EDIT_RESULT_FLAG_CHUNK_EMPTY, EDIT_RESULT_NOOP, EditChunkJob, MAX_EDIT_JOBS_PER_FLUSH,
    MAX_EDITS_PER_CHUNK_PER_FLUSH, MAX_EDITS_PER_FLUSH, SURFACE_CACHE_MAX_DIRTY_SPHERES,
    pack_voxel_edit,
};

pub const EDIT_FLUSH_INTERVAL_MS: f64 = 100.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EditLightingImpact {
    pub job_count: u32,
    pub dirty_spheres: Vec<([f32; 3], f32)>,
    pub major_edit_centers: Vec<[f32; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditChunkTarget {
    Ready {
        storage_slot_index: u32,
        generation: u32,
    },
    Empty,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubmittedEditJobMeta {
    pub coordinate: ChunkCoordinate,
    pub storage_slot_index: u32,
    pub generation: u32,
    pub is_vegetation: bool,
}

struct VegetationEdits {
    coordinate: ChunkCoordinate,
    generation: u32,
    packed_edits: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnconfirmedEdit {
    pub(crate) coordinate: ChunkCoordinate,
    pub(crate) voxel_index: u16,
    pub(crate) block_id: u16,
    pub(crate) cause: u8,
}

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
    pub staged_job_metas: Vec<SubmittedEditJobMeta>,
    pub staged_edits: Vec<u32>,
    staged_edit_causes: Vec<u8>,
    pub ring_counts: [EditRingCounts; MAX_FRAMES_IN_FLIGHT as usize],
    pub ring_job_metas: [Vec<SubmittedEditJobMeta>; MAX_FRAMES_IN_FLIGHT as usize],
    pub stats_applied: u64,
    pub stats_noop: u64,
    pub stats_rejected: u64,
    pub stats_deferred: u64,
    ring_unconfirmed: [Vec<UnconfirmedEdit>; MAX_FRAMES_IN_FLIGHT as usize],
    vegetation: VecDeque<VegetationEdits>,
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
            staged_job_metas: Vec::new(),
            staged_edits: Vec::new(),
            staged_edit_causes: Vec::new(),
            ring_counts: [EditRingCounts::default(); MAX_FRAMES_IN_FLIGHT as usize],
            ring_job_metas: std::array::from_fn(|_| Vec::new()),
            stats_applied: 0,
            stats_noop: 0,
            stats_rejected: 0,
            stats_deferred: 0,
            ring_unconfirmed: std::array::from_fn(|_| Vec::new()),
            vegetation: VecDeque::new(),
        }
    }

    pub fn enqueue(&mut self, world_voxel: [i32; 3], block_id: u32) {
        self.enqueue_with_cause(world_voxel, block_id, vox_mod_abi::EDIT_CAUSE_UNKNOWN);
    }

    pub fn enqueue_with_cause(&mut self, world_voxel: [i32; 3], block_id: u32, cause: u8) {
        if block_id > 65535 {
            return;
        }
        if let Some(&index) = self.lookup.get(&world_voxel) {
            self.queue[index].block_id = block_id;
            self.queue[index].cause = cause;
            return;
        }
        let index = self.queue.len();
        self.queue.push(VoxelEditRequest {
            world_voxel,
            block_id,
            cause,
        });
        self.lookup.insert(world_voxel, index);
    }

    pub fn defer_to_pending(&mut self, chunk: ChunkCoordinate, request: VoxelEditRequest) {
        let list = self.pending.entry(chunk).or_default();
        for existing in list.iter_mut() {
            if existing.world_voxel == request.world_voxel {
                existing.block_id = request.block_id;
                existing.cause = request.cause;
                return;
            }
        }
        list.push(request);
    }

    pub fn flush_due(&self) -> bool {
        if !self.staged_edits.is_empty() {
            return false;
        }
        if self.force_next_flush {
            return !self.queue.is_empty() || !self.pending.is_empty();
        }
        if self.queue.is_empty() && self.pending.is_empty() && self.vegetation.is_empty() {
            return false;
        }
        if EDIT_FLUSH_INTERVAL_MS <= 0.0 {
            return true;
        }
        self.last_flush.elapsed().as_secs_f64() * 1000.0 >= EDIT_FLUSH_INTERVAL_MS
    }

    pub fn has_unresolved_edits_for(&self, coordinate: ChunkCoordinate) -> bool {
        if self.pending.contains_key(&coordinate)
            || self
                .vegetation
                .iter()
                .any(|entry| entry.coordinate == coordinate)
        {
            return true;
        }
        if self
            .queue
            .iter()
            .any(|request| voxel_chunk_and_index(request.world_voxel).0 == coordinate)
        {
            return true;
        }
        if self
            .staged_job_metas
            .iter()
            .any(|meta| meta.coordinate == coordinate)
        {
            return true;
        }
        for slot_index in 0..MAX_FRAMES_IN_FLIGHT as usize {
            if self.ring_counts[slot_index].edit_count > 0
                && self.ring_job_metas[slot_index]
                    .iter()
                    .any(|meta| meta.coordinate == coordinate)
            {
                return true;
            }
        }
        false
    }

    pub(crate) fn unconfirmed_edits(&self) -> Vec<UnconfirmedEdit> {
        let mut submitted_slots: Vec<usize> = (0..MAX_FRAMES_IN_FLIGHT as usize)
            .filter(|&slot_index| self.ring_counts[slot_index].edit_count > 0)
            .collect();
        submitted_slots.sort_unstable_by_key(|&slot_index| {
            self.ring_counts[slot_index].submitted_timeline_value
        });
        let mut edits: Vec<UnconfirmedEdit> = submitted_slots
            .into_iter()
            .flat_map(|slot_index| self.ring_unconfirmed[slot_index].iter().copied())
            .collect();
        edits.extend(self.staged_unconfirmed());
        for (&coordinate, requests) in &self.pending {
            edits.extend(requests.iter().map(|request| UnconfirmedEdit {
                coordinate,
                voxel_index: voxel_chunk_and_index(request.world_voxel).1 as u16,
                block_id: request.block_id as u16,
                cause: request.cause,
            }));
        }
        edits.extend(self.queue.iter().map(|request| {
            let (coordinate, voxel_index) = voxel_chunk_and_index(request.world_voxel);
            UnconfirmedEdit {
                coordinate,
                voxel_index: voxel_index as u16,
                block_id: request.block_id as u16,
                cause: request.cause,
            }
        }));
        edits
    }

    fn staged_unconfirmed(&self) -> Vec<UnconfirmedEdit> {
        self.staged_jobs
            .iter()
            .zip(&self.staged_job_metas)
            .filter(|(_, meta)| !meta.is_vegetation)
            .flat_map(|(job, meta)| {
                let first = job.first_edit as usize;
                let end = first + job.edit_count as usize;
                self.staged_edits[first..end]
                    .iter()
                    .enumerate()
                    .map(move |(offset, &packed_edit)| UnconfirmedEdit {
                        coordinate: meta.coordinate,
                        voxel_index: (packed_edit & 0x7FFF) as u16,
                        block_id: (packed_edit >> 16) as u16,
                        cause: self
                            .staged_edit_causes
                            .get(first + offset)
                            .copied()
                            .unwrap_or(vox_mod_abi::EDIT_CAUSE_UNKNOWN),
                    })
            })
            .collect()
    }

    pub fn staged_lighting_impact(
        &self,
        frame_index: u32,
        frames_in_flight: u32,
    ) -> EditLightingImpact {
        let frame_slot = (frame_index % frames_in_flight) as usize;
        if self.ring_counts[frame_slot].edit_count > 0 || self.staged_edits.is_empty() {
            return EditLightingImpact::default();
        }
        let mut impact = EditLightingImpact::default();
        for (job, meta) in self.staged_jobs.iter().zip(&self.staged_job_metas) {
            if meta.is_vegetation || job.edit_count == 0 {
                continue;
            }
            let first = job.first_edit as usize;
            let end = first + job.edit_count as usize;
            let mut min_world = [i32::MAX; 3];
            let mut max_world = [i32::MIN; 3];
            let mut has_major_cause = false;
            for offset in first..end {
                let packed_edit = self.staged_edits[offset];
                let voxel_index = packed_edit & 0x7FFF;
                let local_x = (voxel_index & 31) as i32;
                let local_z = ((voxel_index >> 5) & 31) as i32;
                let local_y = ((voxel_index >> 10) & 31) as i32;
                let world_x = meta.coordinate[0] * CHUNK_SIZE + local_x;
                let world_y = meta.coordinate[1] * CHUNK_SIZE + local_y;
                let world_z = meta.coordinate[2] * CHUNK_SIZE + local_z;
                min_world[0] = min_world[0].min(world_x);
                min_world[1] = min_world[1].min(world_y);
                min_world[2] = min_world[2].min(world_z);
                max_world[0] = max_world[0].max(world_x);
                max_world[1] = max_world[1].max(world_y);
                max_world[2] = max_world[2].max(world_z);
                let cause = self
                    .staged_edit_causes
                    .get(offset)
                    .copied()
                    .unwrap_or(vox_mod_abi::EDIT_CAUSE_UNKNOWN);
                if !matches!(
                    cause,
                    vox_mod_abi::EDIT_CAUSE_GROWTH
                        | vox_mod_abi::EDIT_CAUSE_SPREAD
                        | vox_mod_abi::EDIT_CAUSE_TICKER
                ) {
                    has_major_cause = true;
                }
            }
            let center = [
                (min_world[0] + max_world[0] + 1) as f32 * 0.5,
                (min_world[1] + max_world[1] + 1) as f32 * 0.5,
                (min_world[2] + max_world[2] + 1) as f32 * 0.5,
            ];
            let half_dx = (max_world[0] - min_world[0] + 1) as f32 * 0.5;
            let half_dy = (max_world[1] - min_world[1] + 1) as f32 * 0.5;
            let half_dz = (max_world[2] - min_world[2] + 1) as f32 * 0.5;
            let half_extent = (half_dx * half_dx + half_dy * half_dy + half_dz * half_dz).sqrt();
            if impact.dirty_spheres.len() < SURFACE_CACHE_MAX_DIRTY_SPHERES {
                impact.dirty_spheres.push((center, half_extent + 8.0));
            }
            if has_major_cause {
                impact.major_edit_centers.push(center);
            }
        }
        impact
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
        #[cfg(debug_assertions)]
        crate::debug::journal::vram_capture::mark_changed_slots(
            self.staged_jobs.iter().map(|job| job.storage_slot_index),
        );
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
        self.ring_unconfirmed[frame_slot] = self.staged_unconfirmed();
        self.ring_counts[frame_slot] = EditRingCounts {
            job_count,
            edit_count,
            submitted_timeline_value: signal_value,
        };
        self.ring_job_metas[frame_slot] = std::mem::take(&mut self.staged_job_metas);
        self.staged_jobs.clear();
        self.staged_edits.clear();
        self.staged_edit_causes.clear();
        job_count
    }

    pub fn collect_feedback<A, F, H>(
        &mut self,
        frames_in_flight: u32,
        completed_graphics: u64,
        edit_results_ptr: *const u32,
        edit_jobs_ptr: *const EditChunkJob,
        voxel_edits_ptr: *const u32,
        mut on_applied: A,
        mut on_rejected: F,
        mut on_chunk_emptied: H,
    ) where
        A: FnMut(SubmittedEditJobMeta, u32),
        F: FnMut(SubmittedEditJobMeta, u32),
        H: FnMut(SubmittedEditJobMeta),
    {
        let mut completed_slots: Vec<usize> = (0..frames_in_flight as usize)
            .filter(|&slot_index| {
                let counts = self.ring_counts[slot_index];
                counts.edit_count > 0
                    && counts.submitted_timeline_value != 0
                    && completed_graphics >= counts.submitted_timeline_value
            })
            .collect();
        completed_slots.sort_unstable_by_key(|&slot_index| {
            self.ring_counts[slot_index].submitted_timeline_value
        });

        for slot_index in completed_slots {
            let previous = self.ring_counts[slot_index];
            let job_base = slot_index * MAX_EDIT_JOBS_PER_FLUSH;
            let mut applied = 0u32;
            let mut noop = 0u32;
            let mut rejected = 0u32;
            let metas = std::mem::take(&mut self.ring_job_metas[slot_index]);
            let mut rejected_items = Vec::new();
            let mut emptied_metas = Vec::new();

            for job_index in 0..previous.job_count as usize {
                let job = unsafe { *edit_jobs_ptr.add(job_base + job_index) };
                let meta = metas.get(job_index).copied();
                for global_index in job.first_edit..job.first_edit + job.edit_count {
                    let raw = unsafe { *edit_results_ptr.add(global_index as usize) };
                    let packed_edit = unsafe { *voxel_edits_ptr.add(global_index as usize) };
                    match raw & EDIT_RESULT_CODE_MASK {
                        EDIT_RESULT_APPLIED => {
                            applied += 1;
                            if let Some(meta) = meta.filter(|meta| !meta.is_vegetation) {
                                on_applied(meta, packed_edit);
                            }
                        }
                        EDIT_RESULT_NOOP => noop += 1,
                        _ => {
                            rejected += 1;
                            if let Some(meta) = meta {
                                rejected_items.push((meta, packed_edit));
                            }
                        }
                    }
                }
                if job.edit_count > 0 {
                    let first_raw = unsafe { *edit_results_ptr.add(job.first_edit as usize) };
                    if (first_raw & EDIT_RESULT_FLAG_CHUNK_EMPTY) != 0
                        && let Some(meta) = meta
                    {
                        emptied_metas.push(meta);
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
            self.ring_unconfirmed[slot_index].clear();

            for (meta, packed_edit) in rejected_items {
                on_rejected(meta, packed_edit);
            }
            for meta in emptied_metas {
                on_chunk_emptied(meta);
            }
        }
    }

    pub fn stage_flush<F, G>(
        &mut self,
        mut lookup_slot: F,
        mut on_staged_edit: G,
    ) -> HashSet<ChunkCoordinate>
    where
        F: FnMut(ChunkCoordinate) -> EditChunkTarget,
        G: FnMut(ChunkCoordinate, [i32; 3], u32, u8),
    {
        self.staged_jobs.clear();
        self.staged_job_metas.clear();
        self.staged_edits.clear();
        self.staged_edit_causes.clear();

        let ready_coords: Vec<ChunkCoordinate> = self
            .pending
            .keys()
            .copied()
            .filter(|&coord| matches!(lookup_slot(coord), EditChunkTarget::Ready { .. }))
            .collect();
        for coord in ready_coords {
            if let Some(list) = self.pending.remove(&coord) {
                for request in list {
                    if self.lookup.contains_key(&request.world_voxel) {
                        continue;
                    }
                    self.enqueue_with_cause(request.world_voxel, request.block_id, request.cause);
                }
            }
        }

        let current_queue = std::mem::take(&mut self.queue);
        self.lookup.clear();

        let mut buckets: HashMap<u32, (SubmittedEditJobMeta, Vec<(u32, u8)>)> = HashMap::new();
        let mut total_staged = 0usize;
        let mut kept = Vec::new();
        let mut dirty_chunks = HashSet::new();

        for request in current_queue {
            let (chunk, voxel_index) = voxel_chunk_and_index(request.world_voxel);
            let (storage_slot_index, generation) = match lookup_slot(chunk) {
                EditChunkTarget::Ready {
                    storage_slot_index,
                    generation,
                } => (storage_slot_index, generation),
                EditChunkTarget::Empty => {
                    if request.block_id == 0 {
                        self.stats_noop += 1;
                    } else {
                        self.defer_to_pending(chunk, request);
                    }
                    continue;
                }
                EditChunkTarget::Unavailable => {
                    self.defer_to_pending(chunk, request);
                    continue;
                }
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
            let (_, bucket) = buckets.entry(storage_slot_index).or_insert_with(|| {
                (
                    SubmittedEditJobMeta {
                        coordinate: chunk,
                        storage_slot_index,
                        generation,
                        is_vegetation: false,
                    },
                    Vec::new(),
                )
            });
            if bucket.len() >= MAX_EDITS_PER_CHUNK_PER_FLUSH {
                kept.push(request);
                self.stats_deferred += 1;
                continue;
            }
            bucket.push((pack_voxel_edit(voxel_index, request.block_id), request.cause));
            total_staged += 1;
            dirty_chunks.insert(chunk);
            on_staged_edit(chunk, request.world_voxel, request.block_id, request.cause);
        }

        for (slot, (meta, bucket)) in buckets {
            let first_edit = self.staged_edits.len() as u32;
            let edit_count = bucket.len() as u32;
            self.staged_jobs.push(EditChunkJob {
                storage_slot_index: slot,
                first_edit,
                edit_count,
                padding: 0,
            });
            self.staged_job_metas.push(meta);
            for (packed_edit, cause) in bucket {
                self.staged_edits.push(packed_edit);
                self.staged_edit_causes.push(cause);
            }
        }

        for request in kept {
            self.enqueue_with_cause(request.world_voxel, request.block_id, request.cause);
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

    pub(crate) fn enqueue_vegetation(
        &mut self,
        coordinate: ChunkCoordinate,
        generation: u32,
        packed_edits: Vec<u32>,
    ) {
        if !packed_edits.is_empty() {
            self.vegetation.push_back(VegetationEdits {
                coordinate,
                generation,
                packed_edits,
            });
        }
    }

    pub(crate) fn stage_vegetation(
        &mut self,
        lookup_slot: impl Fn(ChunkCoordinate) -> EditChunkTarget,
        is_edited: impl Fn(ChunkCoordinate, u16) -> bool,
        mut on_staged_edit: impl FnMut(ChunkCoordinate, u32),
    ) -> HashSet<ChunkCoordinate> {
        let mut dirty_chunks = HashSet::new();
        if self.vegetation.is_empty() {
            return dirty_chunks;
        }
        let _zone = vox_tracy::zone_span("vegetation_stage");
        let mut busy_chunks: HashSet<ChunkCoordinate> = self
            .staged_job_metas
            .iter()
            .map(|meta| meta.coordinate)
            .collect();
        let unconfirmed: HashSet<(ChunkCoordinate, u16)> = self
            .ring_unconfirmed
            .iter()
            .flatten()
            .map(|edit| (edit.coordinate, edit.voxel_index))
            .collect();
        let mut delayed = VecDeque::new();
        while let Some(mut entry) = self.vegetation.pop_front() {
            let EditChunkTarget::Ready {
                storage_slot_index,
                generation,
            } = lookup_slot(entry.coordinate)
            else {
                continue;
            };
            if generation != entry.generation {
                continue;
            }
            let capacity = (MAX_EDITS_PER_FLUSH - self.staged_edits.len())
                .min(MAX_EDITS_PER_CHUNK_PER_FLUSH);
            if capacity == 0 || self.staged_jobs.len() >= MAX_EDIT_JOBS_PER_FLUSH {
                delayed.push_back(entry);
                break;
            }
            if !busy_chunks.insert(entry.coordinate) {
                delayed.push_back(entry);
                continue;
            }
            entry.packed_edits.retain(|packed_edit| {
                let voxel_index = (packed_edit & 0x7FFF) as u16;
                !is_edited(entry.coordinate, voxel_index)
                    && !unconfirmed.contains(&(entry.coordinate, voxel_index))
            });
            let staged_count = entry.packed_edits.len().min(capacity);
            let first_edit = self.staged_edits.len() as u32;
            for packed_edit in entry.packed_edits.drain(..staged_count) {
                self.staged_edits.push(packed_edit);
                self.staged_edit_causes.push(vox_mod_abi::EDIT_CAUSE_UNKNOWN);
                on_staged_edit(entry.coordinate, packed_edit);
            }
            if staged_count > 0 {
                self.staged_jobs.push(EditChunkJob {
                    storage_slot_index,
                    first_edit,
                    edit_count: staged_count as u32,
                    padding: 0,
                });
                self.staged_job_metas.push(SubmittedEditJobMeta {
                    coordinate: entry.coordinate,
                    storage_slot_index,
                    generation,
                    is_vegetation: true,
                });
                dirty_chunks.insert(entry.coordinate);
            }
            if !entry.packed_edits.is_empty() {
                delayed.push_back(entry);
            }
        }
        delayed.append(&mut self.vegetation);
        self.vegetation = delayed;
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

    #[test]
    fn stage_flush_treats_air_on_empty_as_noop_and_defers_solid_on_empty() {
        let mut manager = EditManager::new();
        manager.enqueue([1, 2, 3], 0);
        manager.enqueue([33, 2, 3], 5);

        let dirty = manager.stage_flush(|_| EditChunkTarget::Empty, |_, _, _, _| {});
        assert!(dirty.is_empty());
        assert_eq!(manager.stats_noop, 1);
        assert!(!manager.pending.contains_key(&[0, 0, 0]));
        assert!(manager.pending.contains_key(&[1, 0, 0]));
        assert_eq!(manager.pending[&[1, 0, 0]][0].block_id, 5);
    }

    #[test]
    fn collect_feedback_detects_empty_flag_and_preserves_result_codes() {
        let mut manager = EditManager::new();
        let meta = SubmittedEditJobMeta {
            coordinate: [2, 1, -1],
            storage_slot_index: 7,
            generation: 42,
            is_vegetation: false,
        };
        let mut jobs = [EditChunkJob::default(); MAX_EDIT_JOBS_PER_FLUSH];
        let mut edits = [0u32; MAX_EDITS_PER_FLUSH];
        let mut results = [0u32; MAX_EDITS_PER_FLUSH];
        results[0] = EDIT_RESULT_APPLIED | EDIT_RESULT_FLAG_CHUNK_EMPTY;
        results[1] = EDIT_RESULT_NOOP;

        manager.staged_jobs.push(EditChunkJob {
            storage_slot_index: 7,
            first_edit: 0,
            edit_count: 2,
            padding: 0,
        });
        manager.staged_job_metas.push(meta);
        manager.staged_edits.extend_from_slice(&[pack_voxel_edit(1, 0), pack_voxel_edit(2, 0)]);

        let count = manager.write_ring(0, 2, 10, jobs.as_mut_ptr(), edits.as_mut_ptr());
        assert_eq!(count, 1);
        assert!(manager.has_unresolved_edits_for([2, 1, -1]));

        let mut emptied = Vec::new();
        let mut rejected = Vec::new();
        manager.collect_feedback(
            2,
            10,
            results.as_ptr(),
            jobs.as_ptr(),
            edits.as_ptr(),
            |_, _| {},
            |m, p| rejected.push((m, p)),
            |m| emptied.push(m),
        );
        assert_eq!(manager.stats_applied, 1);
        assert_eq!(manager.stats_noop, 1);
        assert_eq!(manager.stats_rejected, 0);
        assert!(rejected.is_empty());
        assert_eq!(emptied, vec![meta]);
        assert!(!manager.has_unresolved_edits_for([2, 1, -1]));
    }

    #[test]
    fn has_unresolved_edits_for_blocks_stale_empty_transition() {
        let mut manager = EditManager::new();
        let coord = [3, 0, -2];
        assert!(!manager.has_unresolved_edits_for(coord));
        manager.enqueue([3 * CHUNK_SIZE + 1, 1, -2 * CHUNK_SIZE + 2], 4);
        assert!(manager.has_unresolved_edits_for(coord));
        assert!(!manager.has_unresolved_edits_for([0, 0, 0]));
    }

    #[test]
    fn stage_flush_preserves_edit_cause() {
        let mut manager = EditManager::new();
        manager.enqueue_with_cause([4, 5, 6], 7, vox_mod_abi::EDIT_CAUSE_PLAYER);
        let mut captured = Vec::new();
        let _ = manager.stage_flush(
            |_| EditChunkTarget::Ready {
                storage_slot_index: 1,
                generation: 2,
            },
            |_, voxel, block_id, cause| captured.push((voxel, block_id, cause)),
        );
        assert_eq!(captured, vec![([4, 5, 6], 7, vox_mod_abi::EDIT_CAUSE_PLAYER)]);
    }

    struct RingBuffers {
        jobs: Vec<EditChunkJob>,
        edits: Vec<u32>,
        results: Vec<u32>,
    }

    impl RingBuffers {
        fn new() -> Self {
            Self {
                jobs: vec![EditChunkJob::default(); 2 * MAX_EDIT_JOBS_PER_FLUSH],
                edits: vec![0; 2 * MAX_EDITS_PER_FLUSH],
                results: vec![EDIT_RESULT_APPLIED; 2 * MAX_EDITS_PER_FLUSH],
            }
        }

        fn submit(&mut self, manager: &mut EditManager, frame_index: u32, signal_value: u64) {
            manager.stage_flush(
                |_| EditChunkTarget::Ready {
                    storage_slot_index: 3,
                    generation: 1,
                },
                |_, _, _, _| {},
            );
            let job_count = manager.write_ring(
                frame_index,
                2,
                signal_value,
                self.jobs.as_mut_ptr(),
                self.edits.as_mut_ptr(),
            );
            assert!(job_count > 0);
        }

        fn collect(&self, manager: &mut EditManager, completed: u64) -> (Vec<u32>, Vec<u32>) {
            let mut applied = Vec::new();
            let mut rejected = Vec::new();
            manager.collect_feedback(
                2,
                completed,
                self.results.as_ptr(),
                self.jobs.as_ptr(),
                self.edits.as_ptr(),
                |_, packed_edit| applied.push(packed_edit >> 16),
                |_, packed_edit| rejected.push(packed_edit >> 16),
                |_| {},
            );
            (applied, rejected)
        }
    }

    #[test]
    fn world_edits_applied_follow_submission_order_across_ring_slots() {
        let mut manager = EditManager::new();
        let mut buffers = RingBuffers::new();
        manager.enqueue([1, 2, 3], 4);
        buffers.submit(&mut manager, 1, 10);
        manager.enqueue([1, 2, 3], 5);
        buffers.submit(&mut manager, 0, 11);

        let (applied, rejected) = buffers.collect(&mut manager, 11);

        assert_eq!(applied, vec![4, 5]);
        assert!(rejected.is_empty());
    }

    #[test]
    fn world_edits_are_not_reported_for_rejected_or_noop_results() {
        let mut manager = EditManager::new();
        let mut buffers = RingBuffers::new();
        for voxel_x in 0..4 {
            manager.enqueue([voxel_x, 0, 0], voxel_x as u32 + 1);
        }
        buffers.submit(&mut manager, 0, 10);
        buffers.results[1] = EDIT_RESULT_NOOP;
        buffers.results[2] = crate::voxel_types::EDIT_RESULT_REJECTED_PALETTE_FULL;
        buffers.results[3] = crate::voxel_types::EDIT_RESULT_REJECTED_OVERFLOW;

        let (applied, rejected) = buffers.collect(&mut manager, 10);

        assert_eq!(applied, vec![1]);
        assert_eq!(rejected, vec![3, 4]);
        assert_eq!(manager.stats_applied, 1);
        assert_eq!(manager.stats_noop, 1);
        assert_eq!(manager.stats_rejected, 2);
    }

    #[test]
    fn world_edits_flush_waits_until_staged_edits_reach_the_ring() {
        let mut manager = EditManager::new();
        let mut buffers = RingBuffers::new();
        manager.enqueue([1, 2, 3], 4);
        manager.force_next_flush = true;
        assert!(manager.flush_due());
        manager.stage_flush(
            |_| EditChunkTarget::Ready {
                storage_slot_index: 3,
                generation: 1,
            },
            |_, _, _, _| {},
        );

        manager.enqueue([2, 2, 3], 5);
        manager.force_next_flush = true;
        assert!(!manager.flush_due());

        manager.write_ring(
            0,
            2,
            10,
            buffers.jobs.as_mut_ptr(),
            buffers.edits.as_mut_ptr(),
        );
        assert!(manager.flush_due());
    }

    #[test]
    fn world_edits_newer_request_wins_over_pending_request() {
        let mut manager = EditManager::new();
        let ready = |_| EditChunkTarget::Ready {
            storage_slot_index: 1,
            generation: 1,
        };
        manager.enqueue([1, 2, 3], 4);
        manager.stage_flush(|_| EditChunkTarget::Unavailable, |_, _, _, _| {});
        manager.enqueue([1, 2, 3], 9);
        let mut staged = Vec::new();
        manager.stage_flush(ready, |_, _, block_id, _| staged.push(block_id));
        assert_eq!(staged, vec![9]);
    }

    fn ready_target(_: ChunkCoordinate) -> EditChunkTarget {
        EditChunkTarget::Ready {
            storage_slot_index: 3,
            generation: 5,
        }
    }

    #[test]
    fn vegetation_is_staged_without_becoming_a_player_edit() {
        let mut manager = EditManager::new();
        manager.enqueue_vegetation([0, 0, 0], 5, vec![pack_voxel_edit(1, 9), pack_voxel_edit(2, 9)]);
        assert!(manager.has_unresolved_edits_for([0, 0, 0]));

        let mut applied = Vec::new();
        let dirty = manager.stage_vegetation(
            ready_target,
            |_, voxel_index| voxel_index == 1,
            |_, packed_edit| applied.push(packed_edit),
        );
        assert!(dirty.contains(&[0, 0, 0]));
        assert_eq!(applied, [pack_voxel_edit(2, 9)]);

        let mut jobs = [EditChunkJob::default(); MAX_EDIT_JOBS_PER_FLUSH];
        let mut edits = [0u32; MAX_EDITS_PER_FLUSH];
        let mut results = [0u32; MAX_EDITS_PER_FLUSH];
        results[0] = EDIT_RESULT_APPLIED;
        manager.write_ring(0, 2, 10, jobs.as_mut_ptr(), edits.as_mut_ptr());
        assert!(manager.unconfirmed_edits().is_empty());
        let mut recorded = Vec::new();
        manager.collect_feedback(
            2,
            10,
            results.as_ptr(),
            jobs.as_ptr(),
            edits.as_ptr(),
            |_, packed_edit| recorded.push(packed_edit),
            |_, _| {},
            |_| {},
        );
        assert!(recorded.is_empty());
    }

    #[test]
    fn vegetation_waits_for_the_player_edit_of_the_same_chunk() {
        let mut manager = EditManager::new();
        manager.enqueue([1, 0, 0], 4);
        manager.enqueue_vegetation([0, 0, 0], 5, vec![pack_voxel_edit(1, 9), pack_voxel_edit(2, 9)]);
        manager.stage_flush(ready_target, |_, _, _, _| {});
        let dirty = manager.stage_vegetation(ready_target, |_, _| false, |_, _| {});
        assert!(dirty.is_empty());

        let mut jobs = [EditChunkJob::default(); MAX_EDIT_JOBS_PER_FLUSH];
        let mut edits = [0u32; MAX_EDITS_PER_FLUSH];
        manager.write_ring(0, 2, 10, jobs.as_mut_ptr(), edits.as_mut_ptr());
        let mut applied = Vec::new();
        manager.stage_vegetation(
            ready_target,
            |_, _| false,
            |_, packed_edit| applied.push(packed_edit),
        );
        assert_eq!(applied, [pack_voxel_edit(2, 9)]);
    }

    #[test]
    fn vegetation_of_a_reloaded_chunk_is_dropped() {
        let mut manager = EditManager::new();
        manager.enqueue_vegetation([0, 0, 0], 4, vec![pack_voxel_edit(1, 9)]);
        let dirty = manager.stage_vegetation(ready_target, |_, _| false, |_, _| {});
        assert!(dirty.is_empty());
        assert!(!manager.has_unresolved_edits_for([0, 0, 0]));
    }

    #[test]
    fn staged_lighting_impact_classifies_edit_causes() {
        let mut manager = EditManager::new();
        manager.enqueue_with_cause([1, 2, 3], 4, vox_mod_abi::EDIT_CAUSE_GROWTH);
        manager.stage_flush(ready_target, |_, _, _, _| {});
        let growth_impact = manager.staged_lighting_impact(0, 2);
        assert_eq!(growth_impact.dirty_spheres.len(), 1);
        assert!(growth_impact.major_edit_centers.is_empty());

        let mut player_manager = EditManager::new();
        player_manager.enqueue_with_cause([5, 6, 7], 8, vox_mod_abi::EDIT_CAUSE_PLAYER);
        player_manager.stage_flush(ready_target, |_, _, _, _| {});
        let player_impact = player_manager.staged_lighting_impact(0, 2);
        assert_eq!(player_impact.dirty_spheres.len(), 1);
        assert_eq!(player_impact.major_edit_centers.len(), 1);

        let mut veg_manager = EditManager::new();
        veg_manager.enqueue_vegetation([0, 0, 0], 5, vec![pack_voxel_edit(1, 9)]);
        veg_manager.stage_vegetation(ready_target, |_, _| false, |_, _| {});
        let veg_impact = veg_manager.staged_lighting_impact(0, 2);
        assert!(veg_impact.dirty_spheres.is_empty());
        assert!(veg_impact.major_edit_centers.is_empty());
    }
}
