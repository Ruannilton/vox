use std::collections::HashMap;

use vox_vpack::terrain_fit::{CompiledTerrainFit, TerrainFitMode, terrain_fit_smoothstep};

use crate::voxel_multiblock::MultiblockVoxelEntry;
use crate::voxel_types::BiomeDefinition;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GroundSample {
    pub(crate) height: i32,
    pub(crate) biome_index: u32,
    pub(crate) is_flooded: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TerrainFitOutput {
    pub(crate) vertical_shift: i32,
    pub(crate) terrain_voxels: Vec<MultiblockVoxelEntry>,
    pub(crate) covered_columns: HashMap<[i32; 2], i32>,
}

pub(crate) fn compute_terrain_fit(
    fit: &CompiledTerrainFit,
    structure_voxels: &[MultiblockVoxelEntry],
    anchor_y: i32,
    biomes: &[BiomeDefinition],
    sample_ground: impl Fn(i32, i32) -> GroundSample,
) -> Option<TerrainFitOutput> {
    let _zone = vox_tracy::zone_span("structure_terrain_fit");
    let footprint = footprint_from_entries(structure_voxels);
    if fit.mode == TerrainFitMode::None {
        return Some(TerrainFitOutput {
            vertical_shift: 0,
            terrain_voxels: Vec::new(),
            covered_columns: footprint,
        });
    }
    if footprint.is_empty() {
        return None;
    }

    let mut min_ground = i32::MAX;
    let mut max_ground = i32::MIN;
    let mut column_samples: HashMap<[i32; 2], GroundSample> =
        HashMap::with_capacity(footprint.len());

    for &column in footprint.keys() {
        let sample = sample_ground(column[0], column[1]);
        if sample.is_flooded {
            return None;
        }
        min_ground = min_ground.min(sample.height);
        max_ground = max_ground.max(sample.height);
        column_samples.insert(column, sample);
    }

    let vertical_shift = match fit.mode {
        TerrainFitMode::None => 0,
        TerrainFitMode::Foundation => {
            for (&column, &floor_y) in &footprint {
                let ground_y = column_samples[&column].height;
                let fill_needed = (floor_y - 1) - ground_y;
                let cut_needed = ground_y - (floor_y - 1);
                if fill_needed > fit.max_fill {
                    return None;
                }
                if fit.max_cut > 0 && cut_needed > fit.max_cut {
                    return None;
                }
            }
            0
        }
        TerrainFitMode::Level => {
            if max_ground - min_ground > fit.max_fill + fit.max_cut {
                return None;
            }
            let low_target = max_ground - fit.max_cut;
            let high_target = min_ground + fit.max_fill;
            let target_y = anchor_y.clamp(low_target, high_target);
            let min_floor = footprint.values().copied().min()?;
            target_y - min_floor
        }
    };

    let mut terrain_voxels = Vec::new();
    let mut target_heights: HashMap<[i32; 2], i32> = HashMap::with_capacity(footprint.len());
    let mut covered_columns: HashMap<[i32; 2], i32> = HashMap::with_capacity(footprint.len());

    for (&column, &raw_floor_y) in &footprint {
        let floor_y = raw_floor_y + vertical_shift;
        let target_ground_y = floor_y - 1;
        let sample = column_samples[&column];
        target_heights.insert(column, target_ground_y);
        covered_columns.insert(column, sample.height.max(target_ground_y));

        if target_ground_y > sample.height {
            let foundation_block = resolve_foundation_block(fit, biomes, sample.biome_index);
            for fill_y in (sample.height + 1)..=target_ground_y {
                terrain_voxels.push(MultiblockVoxelEntry {
                    world_voxel: [column[0], fill_y, column[1]],
                    block_id: foundation_block,
                });
            }
        } else if target_ground_y < sample.height {
            for cut_y in (target_ground_y + 1)..=sample.height {
                terrain_voxels.push(MultiblockVoxelEntry {
                    world_voxel: [column[0], cut_y, column[1]],
                    block_id: 0,
                });
            }
        }
    }

    let margin = fit.effective_margin();
    if margin > 0 {
        let mut margin_candidates: HashMap<[i32; 2], (f32, i32)> = HashMap::new();
        for (&column, &target_ground_y) in &target_heights {
            for offset_x in -margin..=margin {
                for offset_z in -margin..=margin {
                    let neighbor = [column[0] + offset_x, column[1] + offset_z];
                    if target_heights.contains_key(&neighbor) {
                        continue;
                    }
                    let distance = ((offset_x * offset_x + offset_z * offset_z) as f32).sqrt();
                    if distance > margin as f32 {
                        continue;
                    }
                    let replace = margin_candidates
                        .get(&neighbor)
                        .is_none_or(|&(existing, _)| distance < existing);
                    if replace {
                        margin_candidates.insert(neighbor, (distance, target_ground_y));
                    }
                }
            }
        }

        for (column, (distance, target_ground_y)) in margin_candidates {
            let sample = sample_ground(column[0], column[1]);
            if sample.is_flooded {
                continue;
            }
            let weight = terrain_fit_smoothstep(1.0 - distance / (margin as f32 + 1.0));
            let blended_y =
                (sample.height as f32 + (target_ground_y - sample.height) as f32 * weight).round()
                    as i32;
            covered_columns.insert(column, sample.height.max(blended_y));

            let (surface_block, subsurface_block) =
                resolve_biome_blocks(biomes, sample.biome_index);
            if blended_y > sample.height {
                for fill_y in (sample.height + 1)..blended_y {
                    terrain_voxels.push(MultiblockVoxelEntry {
                        world_voxel: [column[0], fill_y, column[1]],
                        block_id: subsurface_block,
                    });
                }
                terrain_voxels.push(MultiblockVoxelEntry {
                    world_voxel: [column[0], blended_y, column[1]],
                    block_id: surface_block,
                });
            } else if blended_y < sample.height {
                for cut_y in (blended_y + 1)..=sample.height {
                    terrain_voxels.push(MultiblockVoxelEntry {
                        world_voxel: [column[0], cut_y, column[1]],
                        block_id: 0,
                    });
                }
                terrain_voxels.push(MultiblockVoxelEntry {
                    world_voxel: [column[0], blended_y, column[1]],
                    block_id: surface_block,
                });
            }
        }
    }

    Some(TerrainFitOutput {
        vertical_shift,
        terrain_voxels,
        covered_columns,
    })
}

fn footprint_from_entries(entries: &[MultiblockVoxelEntry]) -> HashMap<[i32; 2], i32> {
    let mut footprint: HashMap<[i32; 2], i32> = HashMap::new();
    for entry in entries {
        if entry.block_id == 0 {
            continue;
        }
        let column = [entry.world_voxel[0], entry.world_voxel[2]];
        footprint
            .entry(column)
            .and_modify(|floor_y| *floor_y = (*floor_y).min(entry.world_voxel[1]))
            .or_insert(entry.world_voxel[1]);
    }
    footprint
}

fn resolve_biome_blocks(biomes: &[BiomeDefinition], biome_index: u32) -> (u16, u16) {
    let Some(biome) = biomes.get(biome_index as usize) else {
        return (1, 1);
    };
    let surface = (biome.bloco_superficie as u16).max(1);
    let subsurface = if biome.bloco_subsuperficie != 0 {
        biome.bloco_subsuperficie as u16
    } else {
        surface
    };
    (surface, subsurface)
}

fn resolve_foundation_block(
    fit: &CompiledTerrainFit,
    biomes: &[BiomeDefinition],
    biome_index: u32,
) -> u16 {
    if let Some(block_id) = fit.foundation_block_id
        && block_id != 0
    {
        return block_id;
    }
    let (_, subsurface) = resolve_biome_blocks(biomes, biome_index);
    subsurface
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_biome() -> BiomeDefinition {
        BiomeDefinition {
            bloco_superficie: 2,
            bloco_subsuperficie: 3,
            ..Default::default()
        }
    }

    fn house_floor(origin: [i32; 3], width: i32, depth: i32) -> Vec<MultiblockVoxelEntry> {
        let mut entries = Vec::new();
        for local_z in 0..depth {
            for local_x in 0..width {
                entries.push(MultiblockVoxelEntry {
                    world_voxel: [origin[0] + local_x, origin[1], origin[2] + local_z],
                    block_id: 5,
                });
            }
        }
        entries
    }

    #[test]
    fn terrain_fit_foundation_fills_slope_and_preserves_water() {
        let fit = CompiledTerrainFit {
            mode: TerrainFitMode::Foundation,
            max_fill: 6,
            max_cut: 4,
            margin: 3,
            foundation_block_id: Some(9),
        };
        let voxels = house_floor([0, 62, 0], 4, 4);
        let output = compute_terrain_fit(&fit, &voxels, 62, &[sample_biome()], |x, _z| {
            GroundSample {
                height: 60 + x.div_euclid(2),
                biome_index: 0,
                is_flooded: x < -1,
            }
        })
        .expect("fundacao deve aceitar encosta suave");
        assert_eq!(output.vertical_shift, 0);
        assert!(output
            .terrain_voxels
            .iter()
            .any(|entry| entry.world_voxel == [0, 61, 0] && entry.block_id == 9));
        assert!(output
            .terrain_voxels
            .iter()
            .all(|entry| entry.world_voxel[0] >= -1));
    }

    #[test]
    fn terrain_fit_rejects_steep_cliff() {
        let fit = CompiledTerrainFit {
            mode: TerrainFitMode::Foundation,
            max_fill: 3,
            max_cut: 2,
            margin: 2,
            foundation_block_id: None,
        };
        let voxels = house_floor([0, 61, 0], 4, 4);
        let output = compute_terrain_fit(&fit, &voxels, 61, &[sample_biome()], |x, _z| {
            GroundSample {
                height: if x < 2 { 60 } else { 75 },
                biome_index: 0,
                is_flooded: false,
            }
        });
        assert!(output.is_none());
    }

    #[test]
    fn terrain_fit_level_shifts_and_blends_margin() {
        let fit = CompiledTerrainFit {
            mode: TerrainFitMode::Level,
            max_fill: 6,
            max_cut: 4,
            margin: 2,
            foundation_block_id: Some(9),
        };
        let voxels = house_floor([0, 64, 0], 4, 4);
        let output = compute_terrain_fit(&fit, &voxels, 64, &[sample_biome()], |x, _z| {
            GroundSample {
                height: 60 + x,
                biome_index: 0,
                is_flooded: false,
            }
        })
        .expect("level deve nivelar encosta");
        assert!(output.covered_columns.contains_key(&[-1, 0]));
        assert!(output.covered_columns.contains_key(&[5, 0]));
        assert!(!output.terrain_voxels.is_empty());
    }
}
