use vox_vpack::terrain_fit::{CompiledTerrainFit, TerrainFitMode};
use vox_vpack::{STRUCTURE_KIND_WFC, StructureDefinition, structure_rotated_size};

use crate::voxel_multiblock::{AabbI32, MultiblockVoxelEntry};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StructureFootprint {
    bounds: AabbI32,
    margin: i32,
}

impl StructureFootprint {
    pub(crate) fn from_definition(
        definition: &StructureDefinition,
        anchor: [i32; 3],
        rotation_yaw: u32,
        fit: &CompiledTerrainFit,
    ) -> Option<Self> {
        if definition.size.contains(&0) {
            return None;
        }
        let size = structure_rotated_size(definition.size, rotation_yaw);
        let min_point: [i32; 3] =
            std::array::from_fn(|axis| anchor[axis] + definition.anchor_offset[axis]);
        let max_point = std::array::from_fn(|axis| min_point[axis] + size[axis] as i32 - 1);
        let follows_ground = definition.kind == STRUCTURE_KIND_WFC;
        Some(Self::new(
            AabbI32 {
                min_point,
                max_point,
            },
            fit,
            follows_ground,
        ))
    }

    pub(crate) fn from_voxels(
        voxels: &[MultiblockVoxelEntry],
        fit: &CompiledTerrainFit,
    ) -> Option<Self> {
        let first = voxels.first()?.world_voxel;
        let mut bounds = AabbI32 {
            min_point: first,
            max_point: first,
        };
        for entry in voxels {
            for axis in 0..3 {
                bounds.min_point[axis] = bounds.min_point[axis].min(entry.world_voxel[axis]);
                bounds.max_point[axis] = bounds.max_point[axis].max(entry.world_voxel[axis]);
            }
        }
        Some(Self::new(bounds, fit, false))
    }

    pub(crate) fn horizontal_area(&self) -> ([i32; 2], [i32; 2]) {
        let AabbI32 {
            min_point,
            max_point,
        } = self.bounds;
        (
            [min_point[0], min_point[2]],
            [0, 2].map(|axis| max_point[axis] - min_point[axis] + 1),
        )
    }

    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        let gap = self.margin.max(other.margin);
        let shares_height = self.bounds.min_point[1] <= other.bounds.max_point[1]
            && other.bounds.min_point[1] <= self.bounds.max_point[1];
        shares_height
            && [0, 2].into_iter().all(|axis| {
                self.bounds.min_point[axis] - gap <= other.bounds.max_point[axis]
                    && other.bounds.min_point[axis] - gap <= self.bounds.max_point[axis]
            })
    }

    fn new(mut bounds: AabbI32, fit: &CompiledTerrainFit, follows_ground: bool) -> Self {
        if follows_ground || fit.mode != TerrainFitMode::None {
            bounds.min_point[1] = i32::MIN;
            bounds.max_point[1] = i32::MAX;
        }
        Self {
            bounds,
            margin: fit.effective_margin(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn house(anchor: [i32; 3], rotation_yaw: u32, margin: i32) -> StructureFootprint {
        let definition = StructureDefinition {
            size: [10, 5, 4],
            ..Default::default()
        };
        let fit = CompiledTerrainFit {
            mode: if margin > 0 {
                TerrainFitMode::Level
            } else {
                TerrainFitMode::None
            },
            margin,
            ..Default::default()
        };
        StructureFootprint::from_definition(&definition, anchor, rotation_yaw, &fit)
            .expect("estrutura com tamanho")
    }

    #[test]
    fn touching_structures_do_not_overlap_but_shared_columns_do() {
        let first = house([0, 60, 0], 0, 0);
        assert!(!first.overlaps(&house([10, 60, 0], 0, 0)));
        assert!(first.overlaps(&house([9, 60, 3], 0, 0)));
        assert!(house([9, 60, 3], 0, 0).overlaps(&first));
    }

    #[test]
    fn rotation_swaps_the_horizontal_sides() {
        let neighbor = house([5, 60, 0], 0, 0);
        assert!(house([0, 60, 0], 0, 0).overlaps(&neighbor));
        assert!(!house([0, 60, 0], 1, 0).overlaps(&neighbor));
    }

    #[test]
    fn height_only_separates_structures_that_keep_the_terrain() {
        assert!(!house([0, 60, 0], 0, 0).overlaps(&house([0, 65, 0], 0, 0)));
        assert!(house([0, 60, 0], 0, 2).overlaps(&house([0, 80, 0], 0, 0)));
    }

    #[test]
    fn terrain_margin_keeps_neighbors_away() {
        let first = house([0, 60, 0], 0, 3);
        assert!(first.overlaps(&house([12, 60, 0], 0, 0)));
        assert!(house([12, 60, 0], 0, 0).overlaps(&first));
        assert!(!first.overlaps(&house([13, 60, 0], 0, 0)));
    }
}
