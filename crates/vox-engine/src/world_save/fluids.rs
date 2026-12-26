use std::collections::BTreeMap;

use vox_save::{NamePalette, RegionData, SavedFluidRun, region_of_chunk};

use crate::voxel_fluid::DormantFluidRun;
use crate::voxel_fluid_worker::FluidCapture;
use crate::voxel_types::{CHUNK_VOXEL_COUNT, ChunkCoordinate};

pub(super) type FluidSections = BTreeMap<[i32; 3], BTreeMap<[i32; 3], Vec<SavedFluidRun>>>;

#[derive(Debug, Default)]
pub(super) struct RestoredFluids {
    pub(super) chunks: Vec<(ChunkCoordinate, Vec<DormantFluidRun>)>,
    pub(super) loaded_sections: FluidSections,
}

pub(super) fn take_fluid_chunks(
    regions: &mut BTreeMap<[i32; 3], RegionData>,
    binding: &[Option<u32>],
) -> RestoredFluids {
    let mut restored = RestoredFluids::default();
    for (&region_coordinate, region) in regions {
        if region.fluids.is_empty() {
            continue;
        }
        restored
            .loaded_sections
            .insert(region_coordinate, region.fluids.clone());
        for (&coordinate, runs) in &mut region.fluids {
            let was_drained = runs.is_empty();
            let mut known = Vec::new();
            runs.retain(|run| {
                let Some(fluid_id) = binding
                    .get(run.fluid as usize)
                    .copied()
                    .flatten()
                    .and_then(|fluid_id| u8::try_from(fluid_id).ok())
                else {
                    return true;
                };
                known.push(DormantFluidRun {
                    start_index: run.start_index,
                    count: run.count,
                    fluid_id,
                    mass: run.mass,
                    boundary_flags: run.boundary_flags,
                    body_id: 0,
                });
                false
            });
            if was_drained || !known.is_empty() {
                restored.chunks.push((coordinate, known));
            }
        }
        region.fluids.retain(|_, runs| !runs.is_empty());
    }
    restored
}

pub(super) fn encode_fluids(
    regions: &mut BTreeMap<[i32; 3], RegionData>,
    loaded_sections: &FluidSections,
    palette: &mut NamePalette,
    fluid_names: &[String],
    capture: Option<FluidCapture>,
) {
    let Some(capture) = capture else {
        for region in regions.values_mut() {
            region.fluids.clear();
        }
        for (&region_coordinate, chunks) in loaded_sections {
            regions.entry(region_coordinate).or_default().fluids = chunks.clone();
        }
        return;
    };
    for (coordinate, runs) in capture {
        let mut saved = Vec::with_capacity(runs.len());
        for run in runs {
            let Some(name) = fluid_names
                .get(usize::from(run.fluid_id))
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            saved.push(SavedFluidRun {
                start_index: run.start_index,
                count: run.count,
                fluid: palette.index_of_or_insert(name),
                mass: run.mass,
                boundary_flags: run.boundary_flags,
            });
        }
        let chunks = &mut regions
            .entry(region_of_chunk(coordinate))
            .or_default()
            .fluids;
        if let Some(preserved) = chunks.remove(&coordinate) {
            let unoccupied = subtract_runs(&preserved, &saved);
            saved.extend(unoccupied);
        }
        chunks.insert(coordinate, saved);
    }
}

fn subtract_runs(preserved: &[SavedFluidRun], occupied: &[SavedFluidRun]) -> Vec<SavedFluidRun> {
    let mut taken = vec![false; CHUNK_VOXEL_COUNT];
    for run in occupied {
        for voxel_index in run_range(run) {
            taken[voxel_index] = true;
        }
    }
    let mut remaining: Vec<SavedFluidRun> = Vec::new();
    for run in preserved {
        let mut open_run = false;
        for voxel_index in run_range(run) {
            if taken[voxel_index] {
                open_run = false;
            } else if open_run && let Some(last) = remaining.last_mut() {
                last.count += 1;
            } else {
                remaining.push(SavedFluidRun {
                    start_index: voxel_index as u16,
                    count: 1,
                    ..*run
                });
                open_run = true;
            }
        }
    }
    remaining
}

fn run_range(run: &SavedFluidRun) -> std::ops::Range<usize> {
    let start = usize::from(run.start_index).min(CHUNK_VOXEL_COUNT);
    start..(start + usize::from(run.count)).min(CHUNK_VOXEL_COUNT)
}
