use std::collections::{BTreeMap, BTreeSet};
use std::panic::Location;

use ash::vk;
use parking_lot::Mutex;
use vox_journal::{
    ArrayWindow, ElementKind, JournalChange, JournalSource, JournalValue, SubjectId, SubjectKind,
};

use crate::vulkan::{GpuBuffer, GpuContext};

use super::fields::{field, text_fields};

const BYTES_PER_MIB: u64 = 1024 * 1024;
const BLOCK_BYTES: u64 = 64;
const SMALL_BUFFER_BYTES: u64 = BYTES_PER_MIB;

static REGISTRY: Mutex<BufferRegistry> = Mutex::new(BufferRegistry {
    buffers: BTreeMap::new(),
    changed_slots: BTreeSet::new(),
    next_order: 0,
});

pub struct VramCapture {
    planner: CopyPlanner,
    budget_bytes: u64,
    frames: Vec<FrameCopies>,
}

struct FrameCopies {
    staging: GpuBuffer,
    tick: u64,
    regions: Vec<CopiedRegion>,
}

struct CopiedRegion {
    name: String,
    total_bytes: u64,
    source_offset: u64,
    staging_offset: u64,
    size: u64,
}

struct BufferRegistry {
    buffers: BTreeMap<u64, TrackedBuffer>,
    changed_slots: BTreeSet<u32>,
    next_order: u64,
}

struct TrackedBuffer {
    handle: vk::Buffer,
    name: String,
    origin: String,
    size: u64,
    slot_bytes: Option<u64>,
    described: bool,
}

#[derive(Default)]
struct CopyPlanner {
    small_cursor: Cursor,
    large_cursor: Cursor,
}

#[derive(Clone, Copy, Default)]
struct Cursor {
    order: u64,
    offset: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CopyRange {
    order: u64,
    offset: u64,
    size: u64,
}

#[derive(Clone, Copy)]
struct PlannedBuffer {
    order: u64,
    size: u64,
    slot_bytes: Option<u64>,
}

macro_rules! name_buffers {
    ($owner:expr; $($field:ident),+ $(,)?) => {
        $(
            crate::debug::journal::vram_capture::name_buffer(
                &$owner.$field,
                stringify!($field),
                None,
            );
        )+
    };
    ($owner:expr, slots = $slots:expr; $($field:ident),+ $(,)?) => {
        $(
            crate::debug::journal::vram_capture::name_buffer(
                &$owner.$field,
                stringify!($field),
                Some($slots),
            );
        )+
    };
}

pub(crate) use name_buffers;

impl VramCapture {
    pub fn create(gpu: &GpuContext, frames_in_flight: u32) -> ash::prelude::VkResult<Option<Self>> {
        let budget_bytes = tracked_budget_bytes();
        if budget_bytes == 0 {
            return Ok(None);
        }
        let mut frames = Vec::with_capacity(frames_in_flight as usize);
        for _ in 0..frames_in_flight {
            frames.push(FrameCopies {
                staging: GpuBuffer::create_host_random(
                    gpu,
                    budget_bytes,
                    vk::BufferUsageFlags::TRANSFER_DST,
                )?,
                tick: 0,
                regions: Vec::new(),
            });
        }
        Ok(Some(Self {
            planner: CopyPlanner::default(),
            budget_bytes,
            frames,
        }))
    }

    pub fn record(
        &mut self,
        gpu: &GpuContext,
        command_buffer: vk::CommandBuffer,
        frame_index: usize,
    ) {
        let Some(session) = super::active() else {
            return;
        };
        let _zone = vox_tracy::zone_span("journal_vram_record");
        let frame = &mut self.frames[frame_index];
        frame.tick = session.current_tick();
        frame.regions.clear();

        let mut registry = REGISTRY.lock();
        let planned: Vec<PlannedBuffer> = registry
            .buffers
            .iter()
            .map(|(&order, buffer)| PlannedBuffer {
                order,
                size: buffer.size,
                slot_bytes: buffer.slot_bytes,
            })
            .collect();
        let ranges = self
            .planner
            .plan(&planned, &mut registry.changed_slots, self.budget_bytes);
        if ranges.is_empty() {
            return;
        }

        let before_copy = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COPY)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)];
        let after_copy = [
            vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COPY)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ),
            vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COPY)
                .src_access_mask(vk::AccessFlags2::TRANSFER_READ)
                .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .dst_access_mask(vk::AccessFlags2::MEMORY_WRITE),
        ];
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                command_buffer,
                &vk::DependencyInfo::default().memory_barriers(&before_copy),
            );
        }
        let mut staging_offset = 0;
        for group in ranges.chunk_by(|left, right| left.order == right.order) {
            let Some(buffer) = registry.buffers.get_mut(&group[0].order) else {
                continue;
            };
            if !buffer.described {
                buffer.described = true;
                describe_buffer(session, frame.tick, buffer);
            }
            let mut copies = Vec::with_capacity(group.len());
            for range in group {
                copies.push(
                    vk::BufferCopy::default()
                        .src_offset(range.offset)
                        .dst_offset(staging_offset)
                        .size(range.size),
                );
                frame.regions.push(CopiedRegion {
                    name: buffer.name.clone(),
                    total_bytes: buffer.size,
                    source_offset: range.offset,
                    staging_offset,
                    size: range.size,
                });
                staging_offset += range.size.next_multiple_of(BLOCK_BYTES);
            }
            unsafe {
                gpu.device.cmd_copy_buffer(
                    command_buffer,
                    buffer.handle,
                    frame.staging.handle,
                    &copies,
                );
            }
        }
        unsafe {
            gpu.device.cmd_pipeline_barrier2(
                command_buffer,
                &vk::DependencyInfo::default().memory_barriers(&after_copy),
            );
        }
    }

    pub fn collect(&mut self, gpu: &GpuContext, frame_index: usize) {
        let Some(session) = super::active() else {
            return;
        };
        let frame = &mut self.frames[frame_index];
        if frame.regions.is_empty() {
            return;
        }
        let _zone = vox_tracy::zone_span("journal_vram_collect");
        if let Err(error) = frame.staging.invalidate_allocation(gpu) {
            tracing::error!("Journal: falha ao ler a copia da VRAM: {error}");
            frame.regions.clear();
            return;
        }
        for region in frame.regions.drain(..) {
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    frame.staging.mapped_ptr.add(region.staging_offset as usize),
                    region.size as usize,
                )
            }
            .to_vec();
            session.writer.submit(
                vram_subject(&region.name),
                JournalSource::Gpu,
                frame.tick,
                JournalChange::Update(vec![(
                    "bytes".into(),
                    JournalValue::Window(ArrayWindow {
                        element: ElementKind::Hex32,
                        total_bytes: region.total_bytes,
                        offset: region.source_offset,
                        bytes,
                    }),
                )]),
            );
        }
    }

    pub fn collect_all(&mut self, gpu: &GpuContext, next_frame_index: usize) {
        for distance in 0..self.frames.len() {
            self.collect(gpu, (next_frame_index + distance) % self.frames.len());
        }
    }

    pub fn destroy(&mut self, gpu: &GpuContext) {
        for frame in &mut self.frames {
            frame.staging.destroy(gpu);
        }
    }
}

impl BufferRegistry {
    fn unique_name(&self, name: &str) -> String {
        std::iter::once(name.to_owned())
            .chain((2..).map(|copy| format!("{name}_{copy}")))
            .find(|candidate| {
                self.buffers
                    .values()
                    .all(|buffer| buffer.name != *candidate)
            })
            .unwrap_or_else(|| name.to_owned())
    }
}

impl CopyPlanner {
    fn plan(
        &mut self,
        buffers: &[PlannedBuffer],
        changed_slots: &mut BTreeSet<u32>,
        budget_bytes: u64,
    ) -> Vec<CopyRange> {
        let mut ranges = Vec::new();
        let mut remaining = budget_bytes / BLOCK_BYTES * BLOCK_BYTES;
        while let Some(&slot) = changed_slots.first() {
            let slot_ranges = slot_ranges(buffers, slot);
            let slot_bytes: u64 = slot_ranges.iter().map(aligned_size).sum();
            if slot_bytes > remaining {
                if ranges.is_empty() {
                    changed_slots.clear();
                }
                break;
            }
            remaining -= slot_bytes;
            ranges.extend(slot_ranges);
            changed_slots.pop_first();
        }
        let (small, large): (Vec<PlannedBuffer>, Vec<PlannedBuffer>) = buffers
            .iter()
            .filter(|buffer| buffer.size > 0)
            .partition(|buffer| buffer.size <= SMALL_BUFFER_BYTES);
        let small_budget = if large.is_empty() {
            remaining
        } else {
            remaining / 2 / BLOCK_BYTES * BLOCK_BYTES
        };
        remaining -= rotate(&small, &mut self.small_cursor, small_budget, &mut ranges);
        rotate(&large, &mut self.large_cursor, remaining, &mut ranges);
        merge_ranges(ranges)
    }
}

pub(crate) fn capture_usage(usage: vk::BufferUsageFlags) -> vk::BufferUsageFlags {
    if holds_state(usage) && tracked_budget_bytes() > 0 {
        vk::BufferUsageFlags::TRANSFER_SRC
    } else {
        vk::BufferUsageFlags::empty()
    }
}

pub(crate) fn track_buffer(
    handle: vk::Buffer,
    size: u64,
    usage: vk::BufferUsageFlags,
    origin: &Location<'_>,
) {
    if !holds_state(usage) || tracked_budget_bytes() == 0 {
        return;
    }
    let file_stem = origin
        .file()
        .rsplit(['/', '\\'])
        .next()
        .and_then(|file| file.strip_suffix(".rs"))
        .unwrap_or("buffer");
    let mut registry = REGISTRY.lock();
    let order = registry.next_order;
    registry.next_order += 1;
    let name = registry.unique_name(&format!("{file_stem}_{}", origin.line()));
    registry.buffers.insert(
        order,
        TrackedBuffer {
            handle,
            name,
            origin: format!("{}:{}", origin.file(), origin.line()),
            size,
            slot_bytes: None,
            described: false,
        },
    );
}

pub(crate) fn untrack_buffer(handle: vk::Buffer) {
    if tracked_budget_bytes() > 0 {
        REGISTRY
            .lock()
            .buffers
            .retain(|_, buffer| buffer.handle != handle);
    }
}

pub(crate) fn name_buffer(buffer: &GpuBuffer, name: &str, slot_count: Option<u32>) {
    if tracked_budget_bytes() == 0 {
        return;
    }
    let mut registry = REGISTRY.lock();
    let unique_name = registry.unique_name(name);
    if let Some(tracked) = registry
        .buffers
        .values_mut()
        .find(|tracked| tracked.handle == buffer.handle)
    {
        tracked.name = unique_name;
        tracked.slot_bytes = slot_count
            .filter(|&count| count > 0)
            .map(|count| tracked.size / u64::from(count));
    }
}

pub(crate) fn mark_changed_slots(slots: impl IntoIterator<Item = u32>) {
    if tracked_budget_bytes() > 0 {
        REGISTRY.lock().changed_slots.extend(slots);
    }
}

fn tracked_budget_bytes() -> u64 {
    super::active().map_or(0, |session| {
        session.vram_budget_mib().saturating_mul(BYTES_PER_MIB)
    })
}

fn holds_state(usage: vk::BufferUsageFlags) -> bool {
    usage.intersects(
        vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::UNIFORM_BUFFER
            | vk::BufferUsageFlags::INDIRECT_BUFFER,
    )
}

fn vram_subject(name: &str) -> SubjectId {
    SubjectId::new(SubjectKind::Vram, name)
}

fn describe_buffer(session: &super::JournalSession, tick: u64, buffer: &TrackedBuffer) {
    let mut fields = text_fields([("origin".to_owned(), buffer.origin.clone())]);
    fields.push(field("size", &buffer.size));
    if let Some(slot_bytes) = &buffer.slot_bytes {
        fields.push(field("slot_bytes", slot_bytes));
    }
    session.writer.submit(
        vram_subject(&buffer.name),
        JournalSource::Main,
        tick,
        JournalChange::Update(fields),
    );
}

fn slot_ranges(buffers: &[PlannedBuffer], slot: u32) -> Vec<CopyRange> {
    buffers
        .iter()
        .filter_map(|buffer| {
            let slot_bytes = buffer.slot_bytes?;
            let start = u64::from(slot) * slot_bytes;
            let end = (start + slot_bytes)
                .next_multiple_of(BLOCK_BYTES)
                .min(buffer.size);
            let offset = start / BLOCK_BYTES * BLOCK_BYTES;
            (offset < end).then(|| CopyRange {
                order: buffer.order,
                offset,
                size: end - offset,
            })
        })
        .collect()
}

fn rotate(
    buffers: &[PlannedBuffer],
    cursor: &mut Cursor,
    budget_bytes: u64,
    ranges: &mut Vec<CopyRange>,
) -> u64 {
    if buffers.is_empty() {
        return 0;
    }
    let mut index = buffers
        .iter()
        .position(|buffer| buffer.order >= cursor.order)
        .unwrap_or(0);
    if buffers[index].order != cursor.order || cursor.offset >= buffers[index].size {
        cursor.offset = 0;
    }
    let total_bytes: u64 = buffers
        .iter()
        .map(|buffer| buffer.size.next_multiple_of(BLOCK_BYTES))
        .sum();
    let mut remaining = budget_bytes.min(total_bytes);
    let mut used = 0;
    while remaining > 0 {
        let buffer = buffers[index];
        let size = (buffer.size - cursor.offset).min(remaining);
        let range = CopyRange {
            order: buffer.order,
            offset: cursor.offset,
            size,
        };
        ranges.push(range);
        let consumed = aligned_size(&range);
        remaining -= consumed;
        used += consumed;
        cursor.offset += size;
        if cursor.offset >= buffer.size {
            index = (index + 1) % buffers.len();
            cursor.offset = 0;
        }
        cursor.order = buffers[index].order;
    }
    used
}

fn merge_ranges(mut ranges: Vec<CopyRange>) -> Vec<CopyRange> {
    ranges.sort_unstable();
    let mut merged: Vec<CopyRange> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if last.order == range.order && range.offset <= last.offset + last.size => {
                last.size = last.size.max(range.offset + range.size - last.offset);
            }
            _ => merged.push(range),
        }
    }
    merged
}

fn aligned_size(range: &CopyRange) -> u64 {
    range.size.next_multiple_of(BLOCK_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(order: u64, size: u64, slot_bytes: Option<u64>) -> PlannedBuffer {
        PlannedBuffer {
            order,
            size,
            slot_bytes,
        }
    }

    fn staging_bytes(ranges: &[CopyRange]) -> u64 {
        ranges.iter().map(aligned_size).sum()
    }

    #[test]
    fn rotation_covers_every_byte_within_the_budget() {
        let buffers = [
            buffer(1, 18, None),
            buffer(4, 4096, None),
            buffer(7, 3 * BYTES_PER_MIB + 20, None),
            buffer(9, 2 * BYTES_PER_MIB, Some(4096)),
        ];
        let budget = BYTES_PER_MIB;
        let mut planner = CopyPlanner::default();
        let mut covered: Vec<Vec<bool>> = buffers
            .iter()
            .map(|entry| vec![false; entry.size as usize])
            .collect();
        for _ in 0..12 {
            let ranges = planner.plan(&buffers, &mut BTreeSet::new(), budget);
            assert!(staging_bytes(&ranges) <= budget);
            for range in ranges {
                let index = buffers
                    .iter()
                    .position(|entry| entry.order == range.order)
                    .expect("buffer planejado");
                assert_eq!(range.offset % BLOCK_BYTES, 0);
                covered[index][range.offset as usize..(range.offset + range.size) as usize]
                    .fill(true);
            }
        }
        assert!(covered.iter().flatten().all(|&seen| seen));
    }

    #[test]
    fn changed_slots_come_first_and_leftovers_wait() {
        let buffers = [
            buffer(1, 8 * BYTES_PER_MIB, Some(BYTES_PER_MIB)),
            buffer(2, 80, Some(10)),
        ];
        let mut changed_slots = BTreeSet::from([2, 5, 6]);
        let budget = 2 * BYTES_PER_MIB + 4 * BLOCK_BYTES;
        let mut planner = CopyPlanner::default();
        let ranges = planner.plan(&buffers, &mut changed_slots, budget);
        assert_eq!(changed_slots, BTreeSet::from([6]));
        for slot in [2, 5] {
            assert!(ranges.iter().any(|range| range.order == 1
                && range.offset <= slot * BYTES_PER_MIB
                && range.offset + range.size >= (slot + 1) * BYTES_PER_MIB));
        }
        planner.plan(&buffers, &mut changed_slots, budget);
        assert!(changed_slots.is_empty());
    }

    #[test]
    fn slot_larger_than_the_budget_does_not_block_the_rotation() {
        let buffers = [buffer(1, 8 * BYTES_PER_MIB, Some(4 * BYTES_PER_MIB))];
        let mut changed_slots = BTreeSet::from([1]);
        let ranges = CopyPlanner::default().plan(&buffers, &mut changed_slots, BYTES_PER_MIB);
        assert!(changed_slots.is_empty());
        assert_eq!(staging_bytes(&ranges), BYTES_PER_MIB);
    }

    #[test]
    fn rotation_survives_removed_buffers() {
        let mut planner = CopyPlanner::default();
        let both = [
            buffer(1, 4 * BYTES_PER_MIB, None),
            buffer(2, 4 * BYTES_PER_MIB, None),
        ];
        for _ in 0..5 {
            planner.plan(&both, &mut BTreeSet::new(), BYTES_PER_MIB);
        }
        let ranges = planner.plan(&both[..1], &mut BTreeSet::new(), BYTES_PER_MIB);
        assert_eq!(staging_bytes(&ranges), BYTES_PER_MIB);
    }
}
