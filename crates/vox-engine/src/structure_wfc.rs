use std::collections::BTreeSet;
use std::sync::Arc;

use vox_vpack::{
    MAX_WFC_EXTENT_XZ, MAX_WFC_EXTENT_Y, STRUCTURE_KIND_STATIC, STRUCTURE_KIND_WFC,
    StructureDefinition, VpackWfcRules, WfcGroundCell, WfcRules, WfcSolution, WfcSolveError,
    WfcSolver, assemble_wfc_voxels, structure_rotate_local_coordinate,
    terrain_fit::{CompiledTerrainFit, TerrainFitMode},
};

use crate::voxel_multiblock::MultiblockVoxelEntry;

const GROUND_SAMPLE_STEP: usize = 2;
const GROUND_MARGIN: u32 = 1;

#[derive(Debug)]
pub(crate) struct WfcArea {
    rules: WfcRules,
    solver: WfcSolver,
    piece_definitions: Vec<Option<StructureDefinition>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GroundColumn {
    pub(crate) height: i32,
    pub(crate) is_flooded: bool,
}

impl WfcArea {
    pub(crate) fn emit_voxels(
        &self,
        structure_voxels: &[u32],
        anchor_offset: [i32; 3],
        anchor: [i32; 3],
        rotation_yaw: u32,
        seed: u32,
        fit: &CompiledTerrainFit,
        ground_column: impl Fn([i32; 2]) -> GroundColumn,
        destination: &mut Vec<MultiblockVoxelEntry>,
    ) -> Result<(), WfcSolveError> {
        let _zone = vox_tracy::zone_span("wfc_generate_area");
        let extents = self.rules.extents();
        let area_floor = anchor[1] + anchor_offset[1];
        let ground = self.solver.follows_terrain().then(|| {
            let _ground_zone = vox_tracy::zone_span("wfc_sample_ground");
            let sampled_extents = extents.map(|extent| extent + 2 * GROUND_MARGIN);
            self.sample_ground(area_floor, |[sample_x, sample_z]| {
                let rotated = structure_rotate_local_coordinate(
                    [sample_x, 0, sample_z],
                    sampled_extents,
                    rotation_yaw,
                );
                ground_column([0, 2].map(|axis| {
                    anchor[axis] + anchor_offset[axis] + rotated[axis] as i32 - GROUND_MARGIN as i32
                }))
            })
        });
        let (slack_below, slack_above) = match fit.mode {
            TerrainFitMode::Level => (
                i32::from(fit.max_fill.max(1)),
                i32::from(fit.max_cut.max(1)),
            ),
            TerrainFitMode::Foundation => (i32::from(fit.max_fill.max(1)), 1),
            TerrainFitMode::None => (1, 1),
        };
        let (solution, vertical_shift) = {
            let _solve_zone = vox_tracy::zone_span("wfc_solve");
            match &ground {
                Some(cells) => self.solve_near_ground(seed, cells, slack_below, slack_above)?,
                None => (self.solver.solve_on_flat_ground(seed, 0)?, 0),
            }
        };
        let origin = [
            anchor[0] + anchor_offset[0],
            area_floor + vertical_shift,
            anchor[2] + anchor_offset[2],
        ];
        assemble_wfc_voxels(
            &self.rules,
            &solution,
            |piece_index, voxel| {
                let definition = self.piece_definitions[piece_index]?;
                let linear_index = definition.voxel_offset
                    + (voxel[1] * definition.size[2] + voxel[2]) * definition.size[0]
                    + voxel[0];
                structure_voxels
                    .get(linear_index as usize)
                    .copied()
                    .filter(|&block_id| block_id != 0)
            },
            |position, block_id| {
                let rotated = structure_rotate_local_coordinate(position, extents, rotation_yaw);
                destination.push(MultiblockVoxelEntry {
                    world_voxel: std::array::from_fn(|axis| origin[axis] + rotated[axis] as i32),
                    block_id: block_id.unwrap_or(0) as u16,
                });
            },
        );
        Ok(())
    }

    fn solve_near_ground(
        &self,
        seed: u32,
        ground: &[WfcGroundCell],
        slack_below: i32,
        slack_above: i32,
    ) -> Result<(WfcSolution, i32), WfcSolveError> {
        let solver = self.solver.clone().with_surface_slack(slack_below, slack_above);
        let farthest_shift = self.rules.piece_size[1] as i32;
        let shifts = std::iter::once(0)
            .chain((1..=farthest_shift).flat_map(|distance| [-distance, distance]));
        let mut refusal = WfcSolveError::MinimumDoesNotFit;
        for shift in shifts {
            let attempt = solver.solve(seed, |[x, z]| {
                let cell = ground[(z * self.rules.grid[0] + x) as usize];
                WfcGroundCell {
                    lowest: cell.lowest - shift,
                    highest: cell.highest - shift,
                    ..cell
                }
            });
            match attempt {
                Ok(solution) => return Ok((solution, shift)),
                Err(
                    error @ (WfcSolveError::Impossible { .. } | WfcSolveError::MinimumDoesNotFit),
                ) => refusal = error,
                Err(error) => return Err(error),
            }
        }
        Err(refusal)
    }

    fn sample_ground(
        &self,
        area_floor: i32,
        sample_column: impl Fn([u32; 2]) -> GroundColumn,
    ) -> Vec<WfcGroundCell> {
        let [grid_x, _, grid_z] = self.rules.grid;
        let [width, _, depth] = self.rules.piece_size;
        let samples_x = axis_samples(width, grid_x);
        let samples_z = axis_samples(depth, grid_z);
        let mut cells = vec![
            WfcGroundCell {
                lowest: i32::MAX,
                highest: i32::MIN,
                is_flooded: false,
            };
            (grid_x * grid_z) as usize
        ];
        for &sample_z in &samples_z {
            for &sample_x in &samples_x {
                let column = sample_column([sample_x, sample_z]);
                let height = column.height - area_floor;
                for cell_z in cells_touching(sample_z, depth, grid_z) {
                    for cell_x in cells_touching(sample_x, width, grid_x) {
                        let cell = &mut cells[(cell_z * grid_x + cell_x) as usize];
                        cell.lowest = cell.lowest.min(height);
                        cell.highest = cell.highest.max(height);
                        cell.is_flooded |= column.is_flooded;
                    }
                }
            }
        }
        cells
    }
}

pub(crate) fn build_wfc_areas(
    definitions: &[StructureDefinition],
    names: &[String],
    rules_sources: &[VpackWfcRules],
) -> Result<Vec<Option<Arc<WfcArea>>>, String> {
    let mut areas = vec![None; definitions.len()];
    for source in rules_sources {
        let name = &source.structure_name;
        let structure_index = find_structure(names, name)
            .filter(|&index| {
                definitions
                    .get(index)
                    .is_some_and(|found| found.kind == STRUCTURE_KIND_WFC)
            })
            .ok_or_else(|| format!("regras WFC sem estrutura correspondente: '{name}'"))?;
        let area = build_area(definitions, names, &source.json_source)
            .map_err(|message| format!("estrutura WFC '{name}': {message}"))?;
        validate_reach(&definitions[structure_index], area.rules.extents())
            .map_err(|message| format!("estrutura WFC '{name}': {message}"))?;
        areas[structure_index] = Some(Arc::new(area));
    }
    for (structure_index, definition) in definitions.iter().enumerate() {
        if definition.kind == STRUCTURE_KIND_WFC && areas[structure_index].is_none() {
            return Err(format!("estrutura WFC {structure_index} sem regras"));
        }
    }
    Ok(areas)
}

fn build_area(
    definitions: &[StructureDefinition],
    names: &[String],
    json_source: &str,
) -> Result<WfcArea, String> {
    let rules: WfcRules =
        serde_json::from_str(json_source).map_err(|error| format!("regras invalidas ({error})"))?;
    let solver = WfcSolver::new(&rules).map_err(|error| error.to_string())?;
    let mut piece_definitions = Vec::with_capacity(rules.pieces.len());
    for piece in &rules.pieces {
        let Some(piece_name) = &piece.structure else {
            piece_definitions.push(None);
            continue;
        };
        let definition = find_structure(names, piece_name)
            .and_then(|index| definitions.get(index).copied())
            .filter(|definition| definition.kind == STRUCTURE_KIND_STATIC)
            .ok_or_else(|| format!("peca '{piece_name}' nao e uma estrutura estatica"))?;
        if definition.size != rules.piece_size {
            return Err(format!("peca '{piece_name}' com tamanho diferente"));
        }
        piece_definitions.push(Some(definition));
    }
    Ok(WfcArea {
        rules,
        solver,
        piece_definitions,
    })
}

fn axis_samples(piece_side: u32, piece_count: u32) -> Vec<u32> {
    let first_to_last = piece_side + 2 * GROUND_MARGIN - 1;
    let samples: BTreeSet<u32> = (0..piece_count)
        .flat_map(|piece| {
            (0..first_to_last)
                .step_by(GROUND_SAMPLE_STEP)
                .chain(std::iter::once(first_to_last))
                .map(move |offset| piece * piece_side + offset)
        })
        .collect();
    samples.into_iter().collect()
}

fn cells_touching(sample: u32, piece_side: u32, piece_count: u32) -> std::ops::RangeInclusive<u32> {
    let first = sample.saturating_sub(2 * GROUND_MARGIN) / piece_side;
    let last = (sample / piece_side).min(piece_count - 1);
    first..=last
}

fn find_structure(names: &[String], name: &str) -> Option<usize> {
    names.iter().position(|candidate| candidate == name)
}

fn validate_reach(definition: &StructureDefinition, extents: [u32; 3]) -> Result<(), String> {
    if definition.size != extents {
        return Err("tamanho diferente das regras".to_owned());
    }
    let reach = i64::from(MAX_WFC_EXTENT_XZ);
    let widest = i64::from(extents[0].max(extents[2]));
    let fits_reach = [definition.anchor_offset[0], definition.anchor_offset[2]]
        .into_iter()
        .map(i64::from)
        .all(|offset| offset >= -reach && offset + widest <= reach);
    if widest > reach || extents[1] > MAX_WFC_EXTENT_Y || !fits_reach {
        return Err(format!(
            "a area deve ficar a no maximo {MAX_WFC_EXTENT_XZ} voxels da ancora"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buried_pieces_stay_under_the_ground_in_any_rotation() {
        let faces = r#"{"east":"a","west":"a","up":"a","down":"a","south":"a","north":"a"}"#;
        let source = format!(
            r#"{{"piece_size":[6,4,6],"grid":[8,3,5],"pieces":[
            {{"faces":{faces}}},
            {{"structure":"room","weight":20,"terrain":"buried","faces":{faces}}}]}}"#
        );
        let definitions = [StructureDefinition {
            kind: STRUCTURE_KIND_STATIC,
            size: [6, 4, 6],
            ..Default::default()
        }];
        let area = build_area(&definitions, &["room".to_owned()], &source).expect("area");
        let structure_voxels = vec![7; 6 * 4 * 6];
        let ground_height = |[world_x, _]: [i32; 2]| 60 + world_x.div_euclid(6);
        for rotation_yaw in 0..4 {
            let mut voxels = Vec::new();
            area.emit_voxels(
                &structure_voxels,
                [-20, -8, -10],
                [3, 60, 9],
                rotation_yaw,
                11,
                &CompiledTerrainFit::default(),
                |column| GroundColumn {
                    height: ground_height(column),
                    is_flooded: false,
                },
                &mut voxels,
            )
            .expect("solucao");
            assert!(!voxels.is_empty());
            assert!(voxels.iter().all(|entry| {
                let [x, y, z] = entry.world_voxel;
                y < ground_height([x, z])
            }));
        }
    }

    #[test]
    fn surface_piece_moves_the_area_to_the_ground_and_avoids_water() {
        let faces = r#"{"east":"a","west":"a","up":"a","down":"a","south":"a","north":"a"}"#;
        let source = format!(
            r#"{{"piece_size":[4,6,4],"grid":[6,1,6],"pieces":[
            {{"faces":{faces}}},
            {{"structure":"tower","terrain":"surface","min_count":1,"max_count":1,"faces":{faces}}}]}}"#
        );
        let definitions = [StructureDefinition {
            kind: STRUCTURE_KIND_STATIC,
            size: [4, 6, 4],
            ..Default::default()
        }];
        let area = build_area(&definitions, &["tower".to_owned()], &source).expect("area");
        let structure_voxels = vec![7; 4 * 6 * 4];
        let generate = |ground_column: &dyn Fn([i32; 2]) -> GroundColumn| {
            let mut voxels = Vec::new();
            area.emit_voxels(
                &structure_voxels,
                [0, 0, 0],
                [0, 60, 0],
                0,
                5,
                &CompiledTerrainFit::default(),
                ground_column,
                &mut voxels,
            )
            .map(|()| voxels)
        };
        let voxels = generate(&|[world_x, _]| GroundColumn {
            height: 64,
            is_flooded: world_x < 12,
        })
        .expect("torre em terra firme");
        let lowest = voxels.iter().map(|entry| entry.world_voxel[1]).min();
        assert!(lowest.is_some_and(|floor| (63..=65).contains(&floor)));
        assert!(voxels.iter().all(|entry| entry.world_voxel[0] > 12));
        assert_eq!(
            generate(&|_| GroundColumn {
                height: 64,
                is_flooded: true,
            })
            .expect_err("sem terra firme"),
            WfcSolveError::MinimumDoesNotFit
        );
    }
}
