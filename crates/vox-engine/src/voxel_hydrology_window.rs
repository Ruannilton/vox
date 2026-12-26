use std::sync::Arc;
use std::sync::atomic::{Ordering, fence};

use parking_lot::Mutex;

use crate::voxel_hydrology::{HYDRO_REGION_SIZE, HydrologyTableSlot, hydrology_region_coord};
use crate::voxel_hydrology_stream::{HydroTileMap, HydrologySnapshot, HydrologyStream};
use crate::voxel_multiblock::MultiblockRegistry;
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};
use crate::voxel_water_settlement::GeneratedWater;

pub(crate) const REGION_ENTRY_INVALID: u32 = u32::MAX;
const CHUNK_HYDROLOGY_REACH: i32 = vox_config::HYDROLOGY_CHUNK_REACH as i32;
const CHUNK_WATER_REACH: i32 = 4 * CHUNK_SIZE;

type Region = [i32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegionSlot {
    Empty,
    Retiring { release_value: u64 },
    Ready(Region),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RegionReleaseTimeline {
    pub(crate) completed_value: u64,
    pub(crate) next_release_value: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct RegionTableChange {
    pub(crate) added: Vec<Region>,
    pub(crate) removed: Vec<Region>,
}

pub(crate) struct RegionTileTable {
    side: i32,
    reach: i32,
    slots: Vec<RegionSlot>,
    entries: *mut HydrologyTableSlot,
    tiles: *mut u8,
    tile_bytes: usize,
}

pub(crate) struct HydrologyChange {
    pub(crate) has_new_terrain: bool,
    pub(crate) has_new_water: bool,
}

pub(crate) struct WorkerHydrology {
    stream: Arc<HydrologyStream>,
    table: RegionTileTable,
    snapshot: HydrologySnapshot,
    snapshot_revision: u64,
    ready_tiles: HydroTileMap,
    settled_center: Option<ChunkCoordinate>,
}

unsafe impl Send for RegionTileTable {}

impl RegionTileTable {
    pub(crate) unsafe fn new(
        side: u32,
        reach: u32,
        entries: *mut HydrologyTableSlot,
        tiles: *mut u8,
        tile_bytes: usize,
    ) -> Self {
        let slot_count = (side * side) as usize;
        for slot_index in 0..slot_count {
            unsafe { entries.add(slot_index).write_volatile(empty_entry()) };
        }
        Self {
            side: side as i32,
            reach: reach as i32,
            slots: vec![RegionSlot::Empty; slot_count],
            entries,
            tiles,
            tile_bytes,
        }
    }

    pub(crate) fn update<'tiles>(
        &mut self,
        camera_chunk: ChunkCoordinate,
        timeline: RegionReleaseTimeline,
        write_limit: usize,
        can_retire: impl Fn(Region) -> bool,
        tile_data: impl Fn(Region) -> Option<&'tiles [u8]>,
    ) -> RegionTableChange {
        let mut change = RegionTableChange::default();
        for region in regions_near_chunk(camera_chunk, self.reach) {
            let slot_index = self.slot_index(region);
            match self.slots[slot_index] {
                RegionSlot::Ready(current) if current == region => continue,
                RegionSlot::Ready(current) => {
                    if can_retire(current) {
                        self.retire(slot_index, timeline.next_release_value);
                        change.removed.push(current);
                    }
                    continue;
                }
                RegionSlot::Retiring { release_value }
                    if release_value > timeline.completed_value =>
                {
                    continue;
                }
                RegionSlot::Retiring { .. } | RegionSlot::Empty => {}
            }
            if change.added.len() < write_limit
                && let Some(data) = tile_data(region)
            {
                self.write(slot_index, region, data);
                change.added.push(region);
            }
        }
        change
    }

    pub(crate) fn is_chunk_ready(&self, coordinate: ChunkCoordinate) -> bool {
        self.holds_regions(coordinate, CHUNK_HYDROLOGY_REACH)
    }

    fn holds_window(&self, camera_chunk: ChunkCoordinate) -> bool {
        self.holds_regions(camera_chunk, self.reach)
    }

    fn holds_regions(&self, coordinate: ChunkCoordinate, reach: i32) -> bool {
        regions_near_chunk(coordinate, reach)
            .all(|region| self.slots[self.slot_index(region)] == RegionSlot::Ready(region))
    }

    fn slot_index(&self, region: Region) -> usize {
        (region[0].rem_euclid(self.side) + region[1].rem_euclid(self.side) * self.side) as usize
    }

    fn retire(&mut self, slot_index: usize, release_value: u64) {
        self.slots[slot_index] = RegionSlot::Retiring { release_value };
        unsafe { self.entries.add(slot_index).write_volatile(empty_entry()) };
    }

    fn write(&mut self, slot_index: usize, region: Region, data: &[u8]) {
        assert_eq!(data.len(), self.tile_bytes);
        let entry = HydrologyTableSlot {
            region_x: region[0],
            region_z: region[1],
            tile_index: slot_index as u32,
            reserved: 0,
        };
        unsafe {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                self.tiles.add(slot_index * self.tile_bytes),
                self.tile_bytes,
            );
            fence(Ordering::Release);
            self.entries.add(slot_index).write_volatile(entry);
        }
        self.slots[slot_index] = RegionSlot::Ready(region);
    }
}

impl WorkerHydrology {
    pub(crate) fn new(stream: Arc<HydrologyStream>, table: RegionTileTable) -> Self {
        Self {
            stream,
            table,
            snapshot: HydrologySnapshot::default(),
            snapshot_revision: 0,
            ready_tiles: HydroTileMap::new(),
            settled_center: None,
        }
    }

    pub(crate) fn needs_update(&self, camera_chunk: ChunkCoordinate) -> bool {
        self.settled_center != Some(camera_chunk)
            || self.snapshot_revision != self.stream.revision()
    }

    pub(crate) fn settled_water(&self) -> GeneratedWater {
        self.snapshot.settled_water.clone()
    }

    pub(crate) fn is_water_ready(&self, coordinate: ChunkCoordinate) -> bool {
        self.is_chunk_ready(coordinate)
            && regions_near_chunk(coordinate, CHUNK_WATER_REACH)
                .all(|region| self.snapshot.settled_water.tile(region).is_some())
    }

    pub(crate) fn is_chunk_ready(&self, coordinate: ChunkCoordinate) -> bool {
        self.table.is_chunk_ready(coordinate)
    }

    pub(crate) fn update(
        &mut self,
        camera_chunk: ChunkCoordinate,
        timeline: RegionReleaseTimeline,
        registry: &Mutex<MultiblockRegistry>,
        can_retire: impl Fn(Region) -> bool,
    ) -> HydrologyChange {
        let revision = self.stream.revision();
        let has_new_water = revision != self.snapshot_revision;
        if has_new_water {
            self.snapshot = self.stream.snapshot();
            self.snapshot_revision = revision;
        }
        let available_tiles = &self.snapshot.hydro_tiles;
        let change = self
            .table
            .update(camera_chunk, timeline, usize::MAX, can_retire, |region| {
                available_tiles
                    .get(&region)
                    .map(|tile| bytemuck::cast_slice(tile.samples.as_slice()))
            });
        if self.table.holds_window(camera_chunk) {
            self.settled_center = Some(camera_chunk);
        }
        if change.added.is_empty() && change.removed.is_empty() {
            return HydrologyChange {
                has_new_terrain: false,
                has_new_water,
            };
        }
        for region in &change.removed {
            self.ready_tiles.remove(region);
        }
        for region in &change.added {
            if let Some(tile) = available_tiles.get(region) {
                self.ready_tiles.insert(*region, Arc::clone(tile));
            }
        }
        registry
            .lock()
            .assets
            .replace_hydrology_tiles(self.ready_tiles.clone());
        HydrologyChange {
            has_new_terrain: !change.added.is_empty(),
            has_new_water,
        }
    }
}

pub(crate) fn chunk_reads_region(coordinate: ChunkCoordinate, region: Region) -> bool {
    regions_near_chunk(coordinate, CHUNK_HYDROLOGY_REACH).any(|near| near == region)
}

fn empty_entry() -> HydrologyTableSlot {
    HydrologyTableSlot {
        region_x: 0,
        region_z: 0,
        tile_index: REGION_ENTRY_INVALID,
        reserved: 0,
    }
}

fn regions_near_chunk(coordinate: ChunkCoordinate, reach: i32) -> impl Iterator<Item = Region> {
    let origin = [coordinate[0] * CHUNK_SIZE, coordinate[2] * CHUNK_SIZE];
    let first = hydrology_region_coord(origin[0] - reach, origin[1] - reach);
    let last = hydrology_region_coord(
        origin[0] + CHUNK_SIZE - 1 + reach,
        origin[1] + CHUNK_SIZE - 1 + reach,
    );
    (first[0]..=last[0])
        .flat_map(move |region_x| (first[1]..=last[1]).map(move |region_z| [region_x, region_z]))
}

const _: () = assert!(HYDRO_REGION_SIZE == vox_config::HYDROLOGY_REGION_COLUMNS as i32);

#[cfg(test)]
mod tests {
    use super::*;

    const TILE_BYTES: usize = 4;

    struct TestTable {
        entries: Vec<HydrologyTableSlot>,
        tiles: Vec<u8>,
        table: RegionTileTable,
    }

    impl TestTable {
        fn new(coarse_radius: u32) -> Self {
            let reach = vox_config::hydrology_window_reach(coarse_radius);
            let side = vox_config::hydrology_window_side(reach);
            let slot_count = (side * side) as usize;
            let mut entries = vec![empty_entry(); slot_count];
            let mut tiles = vec![0u8; slot_count * TILE_BYTES];
            let table = unsafe {
                RegionTileTable::new(
                    side,
                    reach,
                    entries.as_mut_ptr(),
                    tiles.as_mut_ptr(),
                    TILE_BYTES,
                )
            };
            Self {
                entries,
                tiles,
                table,
            }
        }

        fn update(
            &mut self,
            camera_chunk: ChunkCoordinate,
            completed_value: u64,
            next_release_value: u64,
            can_retire: bool,
        ) -> RegionTableChange {
            self.table.update(
                camera_chunk,
                RegionReleaseTimeline {
                    completed_value,
                    next_release_value,
                },
                usize::MAX,
                |_| can_retire,
                |region| Some(tile_of(region)),
            )
        }

        fn holds(&self, region: Region) -> bool {
            let slot_index = self.table.slot_index(region);
            let entry = self.entries[slot_index];
            let start = slot_index * TILE_BYTES;
            entry.tile_index as usize == slot_index
                && [entry.region_x, entry.region_z] == region
                && self.tiles[start..start + TILE_BYTES] == *tile_of(region)
        }
    }

    fn tile_of(region: Region) -> &'static [u8] {
        let [region_x, region_z] = region.map(|axis| (axis as i16).to_le_bytes());
        Box::leak(Box::new([
            region_x[0],
            region_x[1],
            region_z[0],
            region_z[1],
        ]))
    }

    #[test]
    fn hydrology_window_regions_never_share_a_slot() {
        for coarse_radius in [4, 14, 24, 26, 32] {
            let test = TestTable::new(coarse_radius);
            for camera_axis in -40..40 {
                let camera = [camera_axis, 0, -camera_axis * 3];
                let mut used = std::collections::HashSet::new();
                for region in regions_near_chunk(camera, test.table.reach) {
                    assert!(
                        used.insert(test.table.slot_index(region)),
                        "{coarse_radius}"
                    );
                }
            }
        }
    }

    #[test]
    fn hydrology_window_keeps_streamed_chunks_ready_far_from_the_origin() {
        let coarse_radius = 26i32;
        let mut test = TestTable::new(coarse_radius as u32);
        for camera_x in [0i32, 1000, -70_000] {
            let camera = [camera_x, 3, -camera_x];
            let frame = camera_x.unsigned_abs() as u64;
            test.update(camera, frame, frame + 3, true);
            test.update(camera, frame + 3, frame + 6, true);
            for offset in [-coarse_radius - 2, 0, coarse_radius + 2] {
                let chunk = [camera[0] + offset, 0, camera[2] - offset];
                assert!(test.table.is_chunk_ready(chunk));
                assert!(
                    regions_near_chunk(chunk, CHUNK_HYDROLOGY_REACH)
                        .all(|region| { test.holds(region) })
                );
            }
            assert!(!test.table.is_chunk_ready([camera[0] + 400, 0, camera[2]]));
        }
    }

    #[test]
    fn hydrology_window_waits_for_readers_before_reusing_a_slot() {
        let mut test = TestTable::new(26);
        test.update([0, 0, 0], 0, 3, true);
        let far_camera = [10_000, 0, 0];
        assert!(test.update(far_camera, 10, 13, false).removed.is_empty());
        assert!(test.holds([0, 0]));
        let retired = test.update(far_camera, 10, 13, true);
        assert!(retired.removed.contains(&[0, 0]) && retired.added.is_empty());
        assert!(!test.holds([0, 0]));
        assert_eq!(
            test.update(far_camera, 12, 15, true),
            RegionTableChange::default()
        );
        let written = test.update(far_camera, 13, 16, true);
        assert_eq!(written.added.len(), retired.removed.len());
        assert!(test.table.is_chunk_ready(far_camera));
    }

    #[test]
    fn hydrology_window_limits_writes_per_update() {
        let mut test = TestTable::new(26);
        let timeline = RegionReleaseTimeline {
            completed_value: 0,
            next_release_value: 3,
        };
        let change = test.table.update(
            [0, 0, 0],
            timeline,
            2,
            |_| true,
            |region| Some(tile_of(region)),
        );
        assert_eq!(change.added.len(), 2);
        assert!(!test.table.is_chunk_ready([0, 0, 0]));
    }
}
