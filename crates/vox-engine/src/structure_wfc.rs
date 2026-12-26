use std::sync::Arc;

use vox_vpack::{
    MAX_WFC_EXTENT_XZ, MAX_WFC_EXTENT_Y, STRUCTURE_KIND_STATIC, STRUCTURE_KIND_WFC,
    StructureDefinition, VpackWfcRules, WfcGroundCell, WfcRules, WfcSolveError, WfcSolver,
    assemble_wfc_voxels, structure_rotate_local_coordinate,
};

use crate::voxel_multiblock::MultiblockVoxelEntry;

const GROUND_SAMPLE_STEP: usize = 4;

#[derive(Debug)]
pub(crate) struct WfcArea {
    rules: WfcRules,
    solver: WfcSolver,
    piece_definitions: Vec<Option<StructureDefinition>>,
}

impl WfcArea {
    pub(crate) fn emit_voxels(
        &self,
        structure_voxels: &[u32],
        anchor_offset: [i32; 3],
        anchor: [i32; 3],
        rotation_yaw: u32,
        seed: u32,
        ground_height: impl Fn([i32; 2]) -> i32,
        destination: &mut Vec<MultiblockVoxelEntry>,
    ) -> Result<(), WfcSolveError> {
        let _zone = vox_tracy::zone_span("wfc_generate_area");
        let extents = self.rules.extents();
        let area_floor = anchor[1] + anchor_offset[1];
        let ground = self.solver.follows_terrain().then(|| {
            let _ground_zone = vox_tracy::zone_span("wfc_sample_ground");
            self.sample_ground(|column| {
                let rotated = structure_rotate_local_coordinate(
                    [column[0], 0, column[1]],
                    extents,
                    rotation_yaw,
                );
                ground_height([
                    anchor[0] + anchor_offset[0] + rotated[0] as i32,
                    anchor[2] + anchor_offset[2] + rotated[2] as i32,
                ]) - area_floor
            })
        });
        let solution = {
            let _solve_zone = vox_tracy::zone_span("wfc_solve");
            match &ground {
                Some(cells) => self
                    .solver
                    .solve(seed, |[x, z]| cells[(z * self.rules.grid[0] + x) as usize])?,
                None => self.solver.solve_on_flat_ground(seed, 0)?,
            }
        };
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
                    world_voxel: std::array::from_fn(|axis| {
                        anchor[axis] + anchor_offset[axis] + rotated[axis] as i32
                    }),
                    block_id: block_id.unwrap_or(0) as u16,
                });
            },
        );
        Ok(())
    }

    fn sample_ground(&self, column_height: impl Fn([u32; 2]) -> i32) -> Vec<WfcGroundCell> {
        let [width, _, depth] = self.rules.piece_size;
        let samples_x = sample_offsets(width);
        let samples_z = sample_offsets(depth);
        (0..self.rules.grid[2])
            .flat_map(|cell_z| (0..self.rules.grid[0]).map(move |cell_x| [cell_x, cell_z]))
            .map(|[cell_x, cell_z]| {
                let mut cell = WfcGroundCell {
                    lowest: i32::MAX,
                    highest: i32::MIN,
                };
                for &offset_z in &samples_z {
                    for &offset_x in &samples_x {
                        let height =
                            column_height([cell_x * width + offset_x, cell_z * depth + offset_z]);
                        cell.lowest = cell.lowest.min(height);
                        cell.highest = cell.highest.max(height);
                    }
                }
                cell
            })
            .collect()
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

fn sample_offsets(side: u32) -> Vec<u32> {
    let last = side.saturating_sub(1);
    (0..last)
        .step_by(GROUND_SAMPLE_STEP)
        .chain(std::iter::once(last))
        .collect()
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
                ground_height,
                &mut voxels,
            )
            .expect("solucao");
            assert!(!voxels.is_empty());
            assert!(voxels.iter().all(|entry| {
                let [x, y, z] = entry.world_voxel;
                y <= ground_height([x, z])
            }));
        }
    }
}
