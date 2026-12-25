use std::sync::Arc;

use vox_vpack::{
    MAX_WFC_EXTENT_XZ, MAX_WFC_EXTENT_Y, STRUCTURE_KIND_STATIC, STRUCTURE_KIND_WFC,
    StructureDefinition, VpackWfcRules, WfcRules, WfcSolveError, WfcSolver, assemble_wfc_voxels,
    structure_rotate_local_coordinate,
};

use crate::voxel_multiblock::MultiblockVoxelEntry;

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
        destination: &mut Vec<MultiblockVoxelEntry>,
    ) -> Result<(), WfcSolveError> {
        let _zone = vox_tracy::zone_span("wfc_generate_area");
        let solution = {
            let _solve_zone = vox_tracy::zone_span("wfc_solve");
            self.solver.solve(seed)?
        };
        let extents = self.rules.extents();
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
