use glam::Vec3;

use crate::model::StaticStructureAsset;

const MAX_HISTORY_ENTRIES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoxelTool {
    Attach,
    Paint,
    Erase,
    BoxFill,
    BoxErase,
    Eyedropper,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoxelPickHit {
    pub voxel: [i32; 3],
    pub adjacent: [i32; 3],
    pub face_normal: [i32; 3],
    pub hit_solid: bool,
}

#[derive(Clone, Debug, Default)]
pub struct StructureHistory {
    undo_stack: Vec<Vec<Option<String>>>,
    redo_stack: Vec<Vec<Option<String>>>,
}

impl StructureHistory {
    pub fn push(&mut self, snapshot: Vec<Option<String>>) {
        if self.undo_stack.len() >= MAX_HISTORY_ENTRIES {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(snapshot);
        self.redo_stack.clear();
    }

    pub fn undo(&mut self, current: &mut Vec<Option<String>>) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        let saved = std::mem::replace(current, prev);
        self.redo_stack.push(saved);
        true
    }

    pub fn redo(&mut self, current: &mut Vec<Option<String>>) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let saved = std::mem::replace(current, next);
        self.undo_stack.push(saved);
        true
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}

pub fn raycast_structure(
    structure: &StaticStructureAsset,
    ray_origin: Vec3,
    ray_direction: Vec3,
    max_visible_y: Option<u32>,
    work_plane_y: i32,
) -> Option<VoxelPickHit> {
    let dir = ray_direction.normalize_or_zero();
    if dir.length_squared() < 1e-8 {
        return None;
    }

    let box_min = Vec3::ZERO;
    let box_max = Vec3::new(
        structure.size[0] as f32,
        max_visible_y
            .map(|y| (y + 1).min(structure.size[1]))
            .unwrap_or(structure.size[1]) as f32,
        structure.size[2] as f32,
    );

    if let Some((t_enter, t_exit)) = intersect_aabb(ray_origin, dir, box_min, box_max) {
        let t_start = (t_enter.max(0.0)) + 1e-4;
        if t_start <= t_exit {
            let start_pos = ray_origin + dir * t_start;
            let mut x = start_pos.x.floor() as i32;
            let mut y = start_pos.y.floor() as i32;
            let mut z = start_pos.z.floor() as i32;

            let step_x = if dir.x >= 0.0 { 1 } else { -1 };
            let step_y = if dir.y >= 0.0 { 1 } else { -1 };
            let step_z = if dir.z >= 0.0 { 1 } else { -1 };

            let t_delta_x = if dir.x.abs() > 1e-7 {
                (1.0 / dir.x).abs()
            } else {
                f32::INFINITY
            };
            let t_delta_y = if dir.y.abs() > 1e-7 {
                (1.0 / dir.y).abs()
            } else {
                f32::INFINITY
            };
            let t_delta_z = if dir.z.abs() > 1e-7 {
                (1.0 / dir.z).abs()
            } else {
                f32::INFINITY
            };

            let mut t_max_x = next_boundary_t(start_pos.x, dir.x, x);
            let mut t_max_y = next_boundary_t(start_pos.y, dir.y, y);
            let mut t_max_z = next_boundary_t(start_pos.z, dir.z, z);

            let mut last_normal = initial_entry_normal(start_pos, box_min, box_max, dir);
            let max_steps =
                (structure.size[0] + structure.size[1] + structure.size[2]) as usize * 2 + 8;

            for _ in 0..max_steps {
                if in_bounds(structure, x, y, z, max_visible_y) && structure.get(x, y, z).is_some() {
                    let adjacent = [
                        x + last_normal[0],
                        y + last_normal[1],
                        z + last_normal[2],
                    ];
                    return Some(VoxelPickHit {
                        voxel: [x, y, z],
                        adjacent,
                        face_normal: last_normal,
                        hit_solid: true,
                    });
                }

                if t_max_x < t_max_y && t_max_x < t_max_z {
                    x += step_x;
                    t_max_x += t_delta_x;
                    last_normal = [-step_x, 0, 0];
                } else if t_max_y < t_max_z {
                    y += step_y;
                    t_max_y += t_delta_y;
                    last_normal = [0, -step_y, 0];
                } else {
                    z += step_z;
                    t_max_z += t_delta_z;
                    last_normal = [0, 0, -step_z];
                }

                if t_start + t_max_x.min(t_max_y).min(t_max_z) > t_exit + 1.5 {
                    break;
                }
            }
        }
    }

    if dir.y.abs() > 1e-6 {
        let plane_y = work_plane_y.clamp(0, structure.size[1] as i32 - 1) as f32;
        let t = (plane_y - ray_origin.y) / dir.y;
        if t > 0.0 {
            let hit = ray_origin + dir * t;
            let gx = hit.x.floor() as i32;
            let gz = hit.z.floor() as i32;
            if gx >= 0
                && gx < structure.size[0] as i32
                && gz >= 0
                && gz < structure.size[2] as i32
            {
                let cell = [gx, work_plane_y.clamp(0, structure.size[1] as i32 - 1), gz];
                return Some(VoxelPickHit {
                    voxel: cell,
                    adjacent: cell,
                    face_normal: [0, 1, 0],
                    hit_solid: false,
                });
            }
        }
    }

    None
}

pub fn apply_tool_at(
    structure: &mut StaticStructureAsset,
    tool: VoxelTool,
    hit: VoxelPickHit,
    brush_block: Option<&str>,
    mirror_x: bool,
    mirror_z: bool,
) -> bool {
    let target = match tool {
        VoxelTool::Attach => hit.adjacent,
        VoxelTool::Paint | VoxelTool::Erase => hit.voxel,
        _ => return false,
    };
    let value = match tool {
        VoxelTool::Erase => None,
        VoxelTool::Attach | VoxelTool::Paint => brush_block.map(ToString::to_string),
        _ => return false,
    };

    let mut changed = false;
    for coord in mirrored_coords(structure.size, target, mirror_x, mirror_z) {
        if structure.set(coord[0], coord[1], coord[2], value.clone()) {
            changed = true;
        }
    }
    changed
}

pub fn apply_box(
    structure: &mut StaticStructureAsset,
    corner_a: [i32; 3],
    corner_b: [i32; 3],
    value: Option<&str>,
    mirror_x: bool,
    mirror_z: bool,
) -> bool {
    let min_x = corner_a[0].min(corner_b[0]);
    let max_x = corner_a[0].max(corner_b[0]);
    let min_y = corner_a[1].min(corner_b[1]);
    let max_y = corner_a[1].max(corner_b[1]);
    let min_z = corner_a[2].min(corner_b[2]);
    let max_z = corner_a[2].max(corner_b[2]);

    let owned = value.map(ToString::to_string);
    let mut changed = false;
    for y in min_y..=max_y {
        for z in min_z..=max_z {
            for x in min_x..=max_x {
                for coord in mirrored_coords(structure.size, [x, y, z], mirror_x, mirror_z) {
                    if structure.set(coord[0], coord[1], coord[2], owned.clone()) {
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}

fn mirrored_coords(
    size: [u32; 3],
    coord: [i32; 3],
    mirror_x: bool,
    mirror_z: bool,
) -> Vec<[i32; 3]> {
    let mut out = vec![coord];
    if mirror_x {
        let mx = size[0] as i32 - 1 - coord[0];
        if mx != coord[0] {
            out.push([mx, coord[1], coord[2]]);
        }
    }
    if mirror_z {
        let len = out.len();
        for idx in 0..len {
            let c = out[idx];
            let mz = size[2] as i32 - 1 - c[2];
            if mz != c[2] {
                out.push([c[0], c[1], mz]);
            }
        }
    }
    out
}

fn in_bounds(
    structure: &StaticStructureAsset,
    x: i32,
    y: i32,
    z: i32,
    max_visible_y: Option<u32>,
) -> bool {
    let y_limit = max_visible_y
        .map(|v| (v + 1).min(structure.size[1]))
        .unwrap_or(structure.size[1]) as i32;
    x >= 0
        && y >= 0
        && z >= 0
        && x < structure.size[0] as i32
        && y < y_limit
        && z < structure.size[2] as i32
}

fn next_boundary_t(origin: f32, dir: f32, cell: i32) -> f32 {
    if dir.abs() <= 1e-7 {
        return f32::INFINITY;
    }
    let next = if dir > 0.0 {
        (cell + 1) as f32
    } else {
        cell as f32
    };
    (next - origin) / dir
}

fn initial_entry_normal(pos: Vec3, min_p: Vec3, max_p: Vec3, dir: Vec3) -> [i32; 3] {
    let eps = 0.02;
    if (pos.x - min_p.x).abs() < eps {
        [-1, 0, 0]
    } else if (pos.x - max_p.x).abs() < eps {
        [1, 0, 0]
    } else if (pos.y - min_p.y).abs() < eps {
        [0, -1, 0]
    } else if (pos.y - max_p.y).abs() < eps {
        [0, 1, 0]
    } else if (pos.z - min_p.z).abs() < eps {
        [0, 0, -1]
    } else if (pos.z - max_p.z).abs() < eps {
        [0, 0, 1]
    } else if dir.y < 0.0 {
        [0, 1, 0]
    } else {
        [0, -1, 0]
    }
}

fn intersect_aabb(origin: Vec3, dir: Vec3, min_p: Vec3, max_p: Vec3) -> Option<(f32, f32)> {
    let mut t_min = f32::NEG_INFINITY;
    let mut t_max = f32::INFINITY;
    for axis in 0..3 {
        let o = origin[axis];
        let d = dir[axis];
        if d.abs() < 1e-8 {
            if o < min_p[axis] || o > max_p[axis] {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (min_p[axis] - o) * inv;
            let mut t2 = (max_p[axis] - o) * inv;
            if t1 > t2 {
                core::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
            if t_min > t_max {
                return None;
            }
        }
    }
    if t_max < 0.0 {
        None
    } else {
        Some((t_min, t_max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dda_raycast_attach_mirror_and_undo_redo() {
        let mut structure = StaticStructureAsset::default_new("test".to_string(), [5, 5, 5]);
        structure.set(2, 0, 2, Some("pedra".to_string()));

        let hit = raycast_structure(
            &structure,
            Vec3::new(2.5, 4.0, 2.5),
            Vec3::new(0.0, -1.0, 0.0),
            None,
            0,
        )
        .expect("deve atingir voxel (2,0,2)");
        assert!(hit.hit_solid);
        assert_eq!(hit.voxel, [2, 0, 2]);
        assert_eq!(hit.adjacent, [2, 1, 2]);

        let mut history = StructureHistory::default();
        history.push(structure.voxels.clone());
        assert!(apply_tool_at(
            &mut structure,
            VoxelTool::Attach,
            hit,
            Some("grama"),
            false,
            false,
        ));
        assert_eq!(structure.get(2, 1, 2), Some("grama"));

        assert!(apply_box(
            &mut structure,
            [0, 0, 0],
            [0, 0, 0],
            Some("pedra"),
            true,
            false,
        ));
        assert_eq!(structure.get(0, 0, 0), Some("pedra"));
        assert_eq!(structure.get(4, 0, 0), Some("pedra"));

        assert!(history.undo(&mut structure.voxels));
        assert_eq!(structure.get(2, 1, 2), None);
        assert!(history.redo(&mut structure.voxels));
        assert_eq!(structure.get(2, 1, 2), Some("grama"));
    }
}
