use tracing::info;

use crate::physics::{PhysicsHandle, PhysicsRayHit, PhysicsRayResult};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::VoxelEngine;
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_types::TargetHighlightUbo;

pub const TARGET_HIGHLIGHT_TINT: f32 = 1.4;
pub const GAMEPLAY_REACH_DISTANCE: f32 = 12.0;

#[derive(Clone, Debug, Default)]
pub struct GameplayManager {
    pub target: PhysicsRayHit,
    pub selected_block: u32,
    pub stats_target_hit: u64,
    pub stats_target_miss: u64,
    pub stats_target_unknown: u64,
    pub stats_edits: u64,
    pub stats_noop: u64,
    pub stats_jumps: u64,
    pub stats_jumps_rejected: u64,
    pub stats_jumps_logged: u64,
}

impl GameplayManager {
    pub fn new() -> Self {
        Self {
            selected_block: 1,
            ..Default::default()
        }
    }

    pub fn update_target(
        &mut self,
        voxel_engine: &VoxelEngine,
        voxel_gpu: &VoxelGpu,
        frame_index: u32,
        origin: [f32; 3],
        direction: [f32; 3],
    ) {
        let _zone = vox_tracy::zone_span("gameplay_target_update");
        self.target = voxel_engine.raycast(origin, direction, GAMEPLAY_REACH_DISTANCE);
        let mut highlight = TargetHighlightUbo::default();
        match self.target.result {
            PhysicsRayResult::Hit => {
                highlight.target_voxel = self.target.voxel;
                highlight.target_valid = 1;
                self.stats_target_hit += 1;
            }
            PhysicsRayResult::Miss => {
                self.stats_target_miss += 1;
            }
            PhysicsRayResult::Unknown => {
                self.stats_target_unknown += 1;
            }
        }
        unsafe {
            let slot_ptr = voxel_gpu
                .target_highlight_ubo
                .mapped_ptr
                .add((frame_index as usize) * (voxel_gpu.target_highlight_alignment as usize))
                as *mut TargetHighlightUbo;
            *slot_ptr = highlight;
        }
    }

    pub fn cycle_selected_block(&mut self, assets: &VoxelAssets, direction: i32) {
        let mut max_block_id: i32 = 1;
        if assets.loaded && assets.block_names.len() > 1 {
            for index in (1..assets.block_names.len()).rev() {
                if !assets.block_names[index].is_empty() {
                    max_block_id = index as i32;
                    break;
                }
            }
        }
        let mut next_id = self.selected_block as i32 + direction;
        if next_id > max_block_id {
            next_id = 1;
        } else if next_id < 1 {
            next_id = max_block_id;
        }
        self.selected_block = next_id as u32;
    }

    pub fn mouse_press(
        &mut self,
        voxel_engine: &VoxelEngine,
        assets: &VoxelAssets,
        button_index: i32,
        player_body_handle: PhysicsHandle,
    ) {
        if button_index == 0 {
            let _zone = vox_tracy::zone_span("gameplay_place_block");
            let hit = self.target;
            let zero_normal = hit.normal == [0, 0, 0];
            if hit.result != PhysicsRayResult::Hit || zero_normal {
                self.stats_noop += 1;
                return;
            }
            let unit_axes = hit.normal.iter().filter(|&&c| c != 0).count();
            if unit_axes != 1 {
                self.stats_noop += 1;
                return;
            }
            let destination = [
                hit.voxel[0] + hit.normal[0],
                hit.voxel[1] + hit.normal[1],
                hit.voxel[2] + hit.normal[2],
            ];
            let Some(sample) = voxel_engine.voxel_get(destination) else {
                self.stats_noop += 1;
                return;
            };
            if assets.block_is_blocking(sample.block_id as u32) {
                self.stats_noop += 1;
                return;
            }
            let player_snapshot = voxel_engine.physics_body_snapshot(player_body_handle);
            if player_snapshot.size[0] > 0.0
                && gameplay_aabb_intersects_voxel(
                    player_snapshot.position,
                    player_snapshot.size,
                    destination,
                )
            {
                self.stats_noop += 1;
                return;
            }
            info!(
                "VS-20 CONSTRUÇÃO place: voxel={:?} normal={:?} dest={:?} id={}",
                hit.voxel, hit.normal, destination, self.selected_block
            );
            voxel_engine.request_voxel_edit(destination, self.selected_block);
            self.stats_edits += 1;
        } else if button_index == 1 {
            let _zone = vox_tracy::zone_span("gameplay_remove_block");
            let hit = self.target;
            if hit.result != PhysicsRayResult::Hit {
                self.stats_noop += 1;
                return;
            }
            info!("VS-20 CONSTRUÇÃO remove: voxel={:?}", hit.voxel);
            voxel_engine.request_voxel_edit(hit.voxel, 0);
            self.stats_edits += 1;
        }
    }

    pub fn jump(&mut self, voxel_engine: &VoxelEngine, player_body_handle: PhysicsHandle) {
        let _zone = vox_tracy::zone_span("gameplay_jump");
        let snapshot = voxel_engine.physics_body_snapshot(player_body_handle);
        if snapshot.size[0] <= 0.0 || !snapshot.grounded || snapshot.frozen {
            self.stats_jumps_rejected += 1;
            info!("VS-20 PULO rejeitado (no ar/congelado)");
            return;
        }
        self.stats_jumps += 1;
        voxel_engine.physics_command_jump(player_body_handle);
    }
}

pub fn gameplay_aabb_intersects_voxel(
    body_minimum: [f32; 3],
    body_size: [f32; 3],
    voxel_coordinate: [i32; 3],
) -> bool {
    for axis in 0..3 {
        if body_minimum[axis] + body_size[axis] <= voxel_coordinate[axis] as f32 {
            return false;
        }
        if voxel_coordinate[axis] as f32 + 1.0 <= body_minimum[axis] {
            return false;
        }
    }
    true
}
