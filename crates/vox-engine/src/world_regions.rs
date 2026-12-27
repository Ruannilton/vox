use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use vox_save::{REGION_CHUNK_SPAN, region_of_chunk};
use vox_vpack::MAX_WFC_EXTENT_XZ;

use crate::voxel_multiblock::SpawnedStructure;
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};
use crate::world_edits::ChunkEdits;
use crate::world_save::VoxelCapture;

pub(crate) const STRUCTURE_REACH_CHUNKS: i32 = MAX_WFC_EXTENT_XZ.div_ceil(CHUNK_SIZE as u32) as i32;

pub(crate) type RegionCoordinate = [i32; 3];

pub(crate) enum RegionCommand {
    Restore {
        region: RegionCoordinate,
        edits: HashMap<ChunkCoordinate, Arc<ChunkEdits>>,
        spawned_structures: Vec<SpawnedStructure>,
    },
    Close {
        region: RegionCoordinate,
    },
    Reopen {
        region: RegionCoordinate,
    },
    Extract {
        region: RegionCoordinate,
        reply: Sender<VoxelCapture>,
    },
    Capture {
        reply: Sender<VoxelCapture>,
    },
    CaptureGate {
        reply: Sender<RegionGate>,
    },
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RegionGate {
    open_regions: Option<HashSet<RegionCoordinate>>,
    closing_regions: Vec<RegionCoordinate>,
}

impl RegionGate {
    pub(crate) fn for_saved_world(has_saved_world: bool) -> Self {
        Self {
            open_regions: has_saved_world.then(HashSet::new),
            closing_regions: Vec::new(),
        }
    }

    pub(crate) fn open(&mut self, region: RegionCoordinate) {
        self.closing_regions.retain(|&closing| closing != region);
        if let Some(open_regions) = &mut self.open_regions {
            open_regions.insert(region);
        }
    }

    pub(crate) fn begin_closing(&mut self, region: RegionCoordinate) {
        self.close(region);
        self.closing_regions.push(region);
    }

    pub(crate) fn close(&mut self, region: RegionCoordinate) {
        self.closing_regions.retain(|&closing| closing != region);
        if let Some(open_regions) = &mut self.open_regions {
            open_regions.remove(&region);
        }
    }

    pub(crate) fn open_regions(&self) -> impl Iterator<Item = RegionCoordinate> + '_ {
        self.open_regions.iter().flatten().copied()
    }

    pub(crate) fn closing_regions(&self) -> &[RegionCoordinate] {
        &self.closing_regions
    }

    pub(crate) fn has_closing(&self) -> bool {
        !self.closing_regions.is_empty()
    }

    pub(crate) fn take_quiet(
        &mut self,
        is_quiet: impl Fn(RegionCoordinate) -> bool,
    ) -> Vec<RegionCoordinate> {
        self.closing_regions
            .extract_if(.., |region| is_quiet(*region))
            .collect()
    }

    pub(crate) fn is_chunk_open(&self, chunk: ChunkCoordinate) -> bool {
        self.open_regions
            .as_ref()
            .is_none_or(|open_regions| open_regions.contains(&region_of_chunk(chunk)))
    }

    pub(crate) fn is_structure_reach_open(&self, chunk: ChunkCoordinate) -> bool {
        let Some(open_regions) = &self.open_regions else {
            return true;
        };
        let first = region_of_chunk(chunk.map(|axis| axis - STRUCTURE_REACH_CHUNKS));
        let last = region_of_chunk(chunk.map(|axis| axis + STRUCTURE_REACH_CHUNKS));
        (first[0]..=last[0]).all(|x| {
            (first[1]..=last[1])
                .all(|y| (first[2]..=last[2]).all(|z| open_regions.contains(&[x, y, z])))
        })
    }
}

pub(crate) fn squared_distance_to_region(chunk: ChunkCoordinate, region: RegionCoordinate) -> i64 {
    (0..3)
        .map(|axis| {
            let first = i64::from(region[axis]) * i64::from(REGION_CHUNK_SPAN);
            let last = first + i64::from(REGION_CHUNK_SPAN) - 1;
            let position = i64::from(chunk[axis]);
            let distance = (first - position).max(position - last).max(0);
            distance * distance
        })
        .sum()
}

pub(crate) fn regions_within(chunk: ChunkCoordinate, radius: i32) -> Vec<RegionCoordinate> {
    let first = region_of_chunk(chunk.map(|axis| axis - radius));
    let last = region_of_chunk(chunk.map(|axis| axis + radius));
    let squared_radius = i64::from(radius) * i64::from(radius);
    let mut regions: Vec<(i64, RegionCoordinate)> = (first[0]..=last[0])
        .flat_map(|x| {
            (first[1]..=last[1]).flat_map(move |y| (first[2]..=last[2]).map(move |z| [x, y, z]))
        })
        .map(|region| (squared_distance_to_region(chunk, region), region))
        .filter(|&(squared_distance, _)| squared_distance <= squared_radius)
        .collect();
    regions.sort_unstable();
    regions.into_iter().map(|(_, region)| region).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_distance_is_measured_to_the_region_box() {
        assert_eq!(squared_distance_to_region([3, 3, 3], [0, 0, 0]), 0);
        assert_eq!(squared_distance_to_region([15, 0, 0], [1, 0, 0]), 1);
        assert_eq!(squared_distance_to_region([0, 0, 0], [-1, -1, 0]), 2);
        assert_eq!(regions_within([8, 8, 8], 4), vec![[0, 0, 0]]);
        let near = regions_within([0, 8, 8], 4);
        assert_eq!(near, vec![[0, 0, 0], [-1, 0, 0]]);
    }

    #[test]
    fn region_gate_without_a_saved_world_is_always_open() {
        let gate = RegionGate::for_saved_world(false);
        assert!(gate.is_chunk_open([100, 0, 0]));
        assert!(gate.is_structure_reach_open([100, 0, 0]));
    }

    #[test]
    fn region_gate_waits_for_every_region_a_structure_can_reach() {
        let mut gate = RegionGate::for_saved_world(true);
        gate.open([0, 0, 0]);
        assert!(gate.is_chunk_open([15, 8, 8]));
        assert!(!gate.is_structure_reach_open([15, 8, 8]));
        assert!(gate.is_structure_reach_open([8, 8, 8]));
        gate.open([1, 0, 0]);
        assert!(gate.is_structure_reach_open([15, 8, 8]));
    }

    #[test]
    fn region_gate_reports_a_closing_region_once_and_forgets_it_when_reopened() {
        let mut gate = RegionGate::for_saved_world(true);
        gate.open([0, 0, 0]);
        gate.begin_closing([0, 0, 0]);
        assert!(!gate.is_chunk_open([0, 0, 0]));
        assert!(gate.take_quiet(|_| false).is_empty());
        gate.open([0, 0, 0]);
        assert!(!gate.has_closing());
        gate.begin_closing([0, 0, 0]);
        assert_eq!(gate.take_quiet(|_| true), vec![[0, 0, 0]]);
        assert!(gate.take_quiet(|_| true).is_empty());
    }
}
