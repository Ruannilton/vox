use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

use vox_vpack::terrain_fit::{CompiledStructureRoads, RoadExitDirection};

use crate::structure_terrain_fit::GroundSample;
use crate::voxel_edit::voxel_chunk_and_index;
use crate::voxel_types::{ChunkCoordinate, pack_voxel_edit};

const ROAD_GRID_STEP: i32 = 4;
const MAX_ROAD_ASTAR_NODES: usize = 8192;
const ROAD_SEARCH_MARGIN: i32 = 24;
const ROAD_CLEARANCE_HEIGHT: i32 = 3;
const WATER_TRAVERSAL_PENALTY: i64 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RoadExit {
    pub(crate) world_voxel: [i32; 3],
    pub(crate) direction: RoadExitDirection,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RoadBlueprint {
    pub(crate) full_stamps: HashMap<ChunkCoordinate, Vec<u32>>,
    pub(crate) coarse_stamps: HashMap<ChunkCoordinate, Vec<u32>>,
    pub(crate) road_columns: HashSet<[i32; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct QueueNode {
    priority: i64,
    cost: i64,
    grid_pos: [i32; 2],
}

impl Ord for QueueNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .priority
            .cmp(&self.priority)
            .then_with(|| other.grid_pos.cmp(&self.grid_pos))
    }
}

impl PartialOrd for QueueNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub(crate) fn canonical_road_pair(first: [i32; 2], second: [i32; 2]) -> ([i32; 2], [i32; 2]) {
    if first <= second {
        (first, second)
    } else {
        (second, first)
    }
}

pub(crate) fn compute_area_road_exits(
    origin: [i32; 3],
    extents: [i32; 3],
    exits: &[RoadExitDirection],
) -> Vec<RoadExit> {
    let center_x = origin[0] + extents[0] / 2;
    let center_z = origin[2] + extents[2] / 2;
    exits
        .iter()
        .copied()
        .map(|direction| {
            let world_voxel = match direction {
                RoadExitDirection::North => [center_x, origin[1], origin[2]],
                RoadExitDirection::South => [center_x, origin[1], origin[2] + extents[2] - 1],
                RoadExitDirection::East => [origin[0] + extents[0] - 1, origin[1], center_z],
                RoadExitDirection::West => [origin[0], origin[1], center_z],
            };
            RoadExit {
                world_voxel,
                direction,
            }
        })
        .collect()
}

pub(crate) fn build_road_blueprint(
    spec: &CompiledStructureRoads,
    start: [i32; 3],
    goal: [i32; 3],
    sample_ground: impl Fn(i32, i32) -> GroundSample,
    sample_water_surface: impl Fn(i32, i32) -> Option<i32>,
) -> Option<RoadBlueprint> {
    let _zone = vox_tracy::zone_span("structure_roads_build");
    if !spec.enabled {
        return None;
    }
    let path = find_road_path(spec, [start[0], start[2]], [goal[0], goal[2]], &sample_ground)?;
    let mut full_stamps: HashMap<ChunkCoordinate, Vec<u32>> = HashMap::new();
    let mut coarse_stamps: HashMap<ChunkCoordinate, Vec<u32>> = HashMap::new();
    let mut road_columns: HashSet<[i32; 2]> = HashSet::new();
    let mut stamp_voxel = |world_voxel: [i32; 3], block_id: u16| {
        let (chunk, voxel_index) = voxel_chunk_and_index(world_voxel);
        full_stamps
            .entry(chunk)
            .or_default()
            .push(pack_voxel_edit(voxel_index, u32::from(block_id)));
        let local_x = (world_voxel[0] - chunk[0] * 32) / 4;
        let local_y = (world_voxel[1] - chunk[1] * 32) / 4;
        let local_z = (world_voxel[2] - chunk[2] * 32) / 4;
        let coarse_index = (local_x + (local_z << 3) + (local_y << 6)) as u32;
        coarse_stamps
            .entry(chunk)
            .or_default()
            .push(pack_voxel_edit(coarse_index, u32::from(block_id)));
    };

    let half_width = (spec.width.max(1) as i32) / 2;
    let mut previous_y: Option<i32> = None;

    for segment in path.windows(2) {
        let from = segment[0];
        let to = segment[1];
        let steps = (to[0] - from[0]).abs().max((to[1] - from[1]).abs()).max(1);
        for step in 0..=steps {
            let center_x = from[0] + ((to[0] - from[0]) * step) / steps;
            let center_z = from[1] + ((to[1] - from[1]) * step) / steps;
            let sample = sample_ground(center_x, center_z);
            let water_surface = sample
                .is_flooded
                .then(|| sample_water_surface(center_x, center_z).unwrap_or(sample.height + 1));

            let raw_y = water_surface.map_or(sample.height, |surface| surface + 1);
            let road_y = match previous_y {
                Some(prev) => prev + (raw_y - prev).clamp(-1, 1),
                None => raw_y,
            };
            previous_y = Some(road_y);

            let road_block = if water_surface.is_some() {
                spec.bridge_block_id
                    .or(spec.default_block_id)
                    .unwrap_or(1)
            } else {
                spec.biome_block_ids
                    .get(&sample.biome_index)
                    .copied()
                    .or(spec.default_block_id)
                    .unwrap_or(1)
            };

            for offset_z in -half_width..=half_width {
                for offset_x in -half_width..=half_width {
                    let world_x = center_x + offset_x;
                    let world_z = center_z + offset_z;
                    road_columns.insert([world_x, world_z]);
                    stamp_voxel([world_x, road_y, world_z], road_block);
                    for clear_y in 1..=ROAD_CLEARANCE_HEIGHT {
                        stamp_voxel([world_x, road_y + clear_y, world_z], 0);
                    }
                    if water_surface.is_some() {
                        let bed_y = sample_ground(world_x, world_z).height;
                        if offset_x == 0 && offset_z == 0 && step == 0 {
                            for pillar_y in (bed_y + 1)..road_y {
                                stamp_voxel([world_x, pillar_y, world_z], road_block);
                            }
                        }
                    }
                }
            }
        }
    }

    for edits in full_stamps.values_mut() {
        edits.sort_unstable_by_key(|packed| packed & 0x7FFF);
        edits.dedup_by_key(|packed| *packed & 0x7FFF);
    }
    for edits in coarse_stamps.values_mut() {
        edits.sort_unstable_by_key(|packed| packed & 0x7FFF);
        edits.dedup_by_key(|packed| *packed & 0x7FFF);
    }

    Some(RoadBlueprint {
        full_stamps,
        coarse_stamps,
        road_columns,
    })
}

fn find_road_path(
    spec: &CompiledStructureRoads,
    start_world: [i32; 2],
    goal_world: [i32; 2],
    sample_ground: impl Fn(i32, i32) -> GroundSample,
) -> Option<Vec<[i32; 2]>> {
    let start_grid = start_world.map(|v| v.div_euclid(ROAD_GRID_STEP));
    let goal_grid = goal_world.map(|v| v.div_euclid(ROAD_GRID_STEP));
    let min_x = start_grid[0].min(goal_grid[0]) - ROAD_SEARCH_MARGIN / ROAD_GRID_STEP;
    let max_x = start_grid[0].max(goal_grid[0]) + ROAD_SEARCH_MARGIN / ROAD_GRID_STEP;
    let min_z = start_grid[1].min(goal_grid[1]) - ROAD_SEARCH_MARGIN / ROAD_GRID_STEP;
    let max_z = start_grid[1].max(goal_grid[1]) + ROAD_SEARCH_MARGIN / ROAD_GRID_STEP;

    let max_delta = (spec.max_slope.max(1) as i32) * ROAD_GRID_STEP;
    let heuristic = |pos: [i32; 2]| -> i64 {
        i64::from((pos[0] - goal_grid[0]).abs() + (pos[1] - goal_grid[1]).abs()) * 4
    };

    let mut open = BinaryHeap::new();
    let mut g_score: HashMap<[i32; 2], i64> = HashMap::new();
    let mut came_from: HashMap<[i32; 2], [i32; 2]> = HashMap::new();
    let mut expanded = 0usize;

    g_score.insert(start_grid, 0);
    open.push(QueueNode {
        priority: heuristic(start_grid),
        cost: 0,
        grid_pos: start_grid,
    });

    while let Some(node) = open.pop() {
        if node.grid_pos == goal_grid {
            let mut path = vec![goal_world];
            let mut current = goal_grid;
            while let Some(&prev) = came_from.get(&current) {
                if prev != start_grid {
                    path.push(prev.map(|v| v * ROAD_GRID_STEP));
                }
                current = prev;
            }
            path.push(start_world);
            path.reverse();
            return Some(path);
        }
        if expanded >= MAX_ROAD_ASTAR_NODES {
            break;
        }
        expanded += 1;

        let current_best = g_score.get(&node.grid_pos).copied().unwrap_or(i64::MAX);
        if node.cost > current_best {
            continue;
        }
        let current_world = node.grid_pos.map(|v| v * ROAD_GRID_STEP);
        let current_sample = sample_ground(current_world[0], current_world[1]);

        for offset in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
            let next = [node.grid_pos[0] + offset[0], node.grid_pos[1] + offset[1]];
            if next[0] < min_x || next[0] > max_x || next[1] < min_z || next[1] > max_z {
                continue;
            }
            let next_world = next.map(|v| v * ROAD_GRID_STEP);
            let next_sample = sample_ground(next_world[0], next_world[1]);
            let height_diff = (next_sample.height - current_sample.height).abs();
            if !next_sample.is_flooded && height_diff > max_delta {
                continue;
            }
            let step_cost = 4
                + i64::from(height_diff) * 2
                + if next_sample.is_flooded {
                    WATER_TRAVERSAL_PENALTY
                } else {
                    0
                };
            let tentative = node.cost + step_cost;
            if tentative < g_score.get(&next).copied().unwrap_or(i64::MAX) {
                g_score.insert(next, tentative);
                came_from.insert(next, node.grid_pos);
                open.push(QueueNode {
                    priority: tentative + heuristic(next),
                    cost: tentative,
                    grid_pos: next,
                });
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn road_path_is_deterministic_continuous_and_builds_bridge() {
        let mut biome_block_ids = HashMap::new();
        biome_block_ids.insert(1, 8);
        let spec = CompiledStructureRoads {
            enabled: true,
            width: 3,
            max_slope: 2,
            exits: vec![RoadExitDirection::East, RoadExitDirection::West],
            default_block_id: Some(4),
            bridge_block_id: Some(7),
            biome_block_ids,
        };
        let ground = |x: i32, _z: i32| GroundSample {
            height: 60 + (x / 8),
            biome_index: if x > 12 { 1 } else { 0 },
            is_flooded: (4..=8).contains(&x),
        };
        let water = |_x: i32, _z: i32| Some(61);
        let first = build_road_blueprint(&spec, [0, 60, 0], [20, 62, 0], ground, water)
            .expect("caminho deve conectar");
        let second = build_road_blueprint(&spec, [0, 60, 0], [20, 62, 0], ground, water)
            .expect("caminho deve ser deterministico");
        assert_eq!(first.road_columns, second.road_columns);
        assert!(first.road_columns.contains(&[0, 0]));
        assert!(first.road_columns.contains(&[20, 0]));
        assert!(first.road_columns.contains(&[6, 0]));
        let has_bridge_block = first
            .full_stamps
            .values()
            .flatten()
            .any(|packed| (packed >> 16) == 7);
        let has_biome_block = first
            .full_stamps
            .values()
            .flatten()
            .any(|packed| (packed >> 16) == 8);
        assert!(has_bridge_block);
        assert!(has_biome_block);
    }
}
