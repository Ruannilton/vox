use std::collections::HashMap;

use tracing::info;
use vox_mod_abi::{
    BeforeBlockBreakEvent, BeforeBlockPlaceEvent, EDIT_CAUSE_PLAYER, EDIT_CAUSE_SUPPORT_COLLAPSE,
    EditGuardVerdict, GUARD_ALLOW, GUARD_DENY, GUARD_PLACE_AND_BREAK, GUARD_REPLACE,
};

use crate::physics::{PhysicsRayHit, PhysicsRayResult};
use crate::voxel_assets::VoxelAssets;
use crate::voxel_engine::VoxelEngine;
use crate::voxel_gpu::VoxelGpu;
use crate::voxel_types::TargetHighlightUbo;
use crate::world_conditions::WorldConditionCatalog;

pub const TARGET_HIGHLIGHT_TINT: f32 = 1.4;
pub const GAMEPLAY_REACH_DISTANCE: f32 = 12.0;
pub const HOTBAR_SLOT_COUNT: usize = 10;

#[derive(Clone, Debug, Default)]
pub struct GameplayManager {
    pub target: PhysicsRayHit,
    pub hotbar_slots: [u32; HOTBAR_SLOT_COUNT],
    pub active_hotbar_slot: usize,
    pub selected_block: u32,
    pub selected_mob_species: u16,
    pub last_placement_allowed: bool,
    pub stats_target_hit: u64,
    pub stats_target_miss: u64,
    pub stats_target_unknown: u64,
    pub stats_edits: u64,
    pub stats_noop: u64,
    pub stats_jumps: u64,
    pub stats_jumps_rejected: u64,
    pub stats_jumps_logged: u64,
    pub stats_collision_events: u64,
}

impl GameplayManager {
    pub fn new() -> Self {
        Self {
            hotbar_slots: [0; HOTBAR_SLOT_COUNT],
            active_hotbar_slot: 0,
            selected_block: 0,
            selected_mob_species: crate::mob::MOB_SPECIES_HERBIVORE_ID,
            last_placement_allowed: true,
            ..Default::default()
        }
    }

    pub fn select_hotbar_slot(&mut self, slot_index: usize) {
        if slot_index >= HOTBAR_SLOT_COUNT {
            return;
        }
        self.active_hotbar_slot = slot_index;
        self.selected_block = self.hotbar_slots[slot_index];
    }

    pub fn set_hotbar_slot(&mut self, slot_index: usize, block_id: u32) {
        if slot_index >= HOTBAR_SLOT_COUNT {
            return;
        }
        self.hotbar_slots[slot_index] = block_id;
        if slot_index == self.active_hotbar_slot {
            self.selected_block = block_id;
        }
    }

    pub fn cycle_hotbar_slot(&mut self, direction: i32) {
        let next = (self.active_hotbar_slot as i32 + direction)
            .rem_euclid(HOTBAR_SLOT_COUNT as i32) as usize;
        self.select_hotbar_slot(next);
    }

    pub fn set_selected_block(&mut self, block_id: u32) {
        if block_id == 0 {
            return;
        }
        self.hotbar_slots[self.active_hotbar_slot] = block_id;
        self.selected_block = block_id;
    }

    pub fn set_selected_mob_species(&mut self, species_id: u16) {
        self.selected_mob_species = species_id;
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
        self.last_placement_allowed = true;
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

    pub fn update_target_with_conditions(
        &mut self,
        voxel_engine: &VoxelEngine,
        voxel_gpu: &VoxelGpu,
        frame_index: u32,
        origin: [f32; 3],
        direction: [f32; 3],
        conditions: &WorldConditionCatalog,
        block_tags: &HashMap<u64, Vec<u32>>,
    ) {
        let target = voxel_engine.raycast(origin, direction, GAMEPLAY_REACH_DISTANCE);
        self.apply_resolved_target(
            voxel_engine,
            voxel_gpu,
            frame_index,
            target,
            conditions,
            block_tags,
        );
    }

    pub fn update_target_with_conditions_and_subvoxels(
        &mut self,
        voxel_engine: &VoxelEngine,
        voxel_gpu: &VoxelGpu,
        frame_index: u32,
        target: PhysicsRayHit,
        conditions: &WorldConditionCatalog,
        block_tags: &HashMap<u64, Vec<u32>>,
    ) {
        self.apply_resolved_target(
            voxel_engine,
            voxel_gpu,
            frame_index,
            target,
            conditions,
            block_tags,
        );
    }

    fn apply_resolved_target(
        &mut self,
        voxel_engine: &VoxelEngine,
        voxel_gpu: &VoxelGpu,
        frame_index: u32,
        target: PhysicsRayHit,
        conditions: &WorldConditionCatalog,
        block_tags: &HashMap<u64, Vec<u32>>,
    ) {
        let _zone = vox_tracy::zone_span("gameplay_target_update");
        self.target = target;
        self.last_placement_allowed = true;
        let mut highlight = TargetHighlightUbo::default();
        match self.target.result {
            PhysicsRayResult::Hit => {
                highlight.target_voxel = self.target.voxel;
                let dest = [
                    self.target.voxel[0] + self.target.normal[0],
                    self.target.voxel[1] + self.target.normal[1],
                    self.target.voxel[2] + self.target.normal[2],
                ];
                let allowed = {
                    let mirror = voxel_engine.mirror().read();
                    conditions.check_placement(self.selected_block, dest, &mirror, block_tags)
                };
                self.last_placement_allowed = allowed;
                highlight.target_valid = if allowed { 1 } else { 2 };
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

    pub fn cycle_selected_block(&mut self, _assets: &VoxelAssets, direction: i32) {
        self.cycle_hotbar_slot(direction);
    }

    pub fn mouse_press_at_body(
        &mut self,
        voxel_engine: &VoxelEngine,
        assets: &VoxelAssets,
        button_index: i32,
        player_body_min: [f32; 3],
        player_body_size: [f32; 3],
    ) {
        let empty_conditions = WorldConditionCatalog::default();
        let empty_tags = HashMap::new();
        self.mouse_press_at_body_with_rules(
            voxel_engine,
            assets,
            button_index,
            player_body_min,
            player_body_size,
            0,
            &empty_conditions,
            &empty_tags,
            |_| EditGuardVerdict::allow(),
            |_| EditGuardVerdict::allow(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn mouse_press_at_body_with_rules(
        &mut self,
        voxel_engine: &VoxelEngine,
        assets: &VoxelAssets,
        button_index: i32,
        player_body_min: [f32; 3],
        player_body_size: [f32; 3],
        actor_entity_bits: u64,
        conditions: &WorldConditionCatalog,
        block_tags: &HashMap<u64, Vec<u32>>,
        mut guard_place: impl FnMut(BeforeBlockPlaceEvent) -> EditGuardVerdict,
        mut guard_break: impl FnMut(BeforeBlockBreakEvent) -> EditGuardVerdict,
    ) {
        if button_index == 0 {
            let _zone = vox_tracy::zone_span("gameplay_place_block");
            if self.selected_block == 0 {
                self.stats_noop += 1;
                return;
            }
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
            if player_body_size[0] > 0.0
                && gameplay_aabb_intersects_voxel(player_body_min, player_body_size, destination)
            {
                self.stats_noop += 1;
                return;
            }
            let placement_ok = {
                let mirror = voxel_engine.mirror().read();
                conditions.check_placement(self.selected_block, destination, &mirror, block_tags)
            };
            if !placement_ok {
                self.last_placement_allowed = false;
                self.stats_noop += 1;
                return;
            }
            let verdict = guard_place(BeforeBlockPlaceEvent {
                x: destination[0],
                y: destination[1],
                z: destination[2],
                existing_block_id: u32::from(sample.block_id),
                placed_block_id: self.selected_block,
                face_dx: hit.normal[0] as i8,
                face_dy: hit.normal[1] as i8,
                face_dz: hit.normal[2] as i8,
                cause: EDIT_CAUSE_PLAYER,
                actor_entity_bits,
            });
            match verdict.action {
                GUARD_DENY => {
                    self.last_placement_allowed = false;
                    self.stats_noop += 1;
                }
                GUARD_REPLACE => {
                    voxel_engine.request_voxel_edit_with_cause(
                        destination,
                        verdict.replacement_block_id,
                        EDIT_CAUSE_PLAYER,
                    );
                    self.stats_edits += 1;
                }
                GUARD_PLACE_AND_BREAK => {
                    voxel_engine.request_voxel_edit_with_cause(
                        destination,
                        self.selected_block,
                        EDIT_CAUSE_PLAYER,
                    );
                    voxel_engine.request_voxel_edit_with_cause(
                        destination,
                        0,
                        EDIT_CAUSE_SUPPORT_COLLAPSE,
                    );
                    self.stats_edits += 2;
                }
                GUARD_ALLOW | _ => {
                    info!(
                        "Place: voxel={:?} normal={:?} dest={:?} id={}",
                        hit.voxel, hit.normal, destination, self.selected_block
                    );
                    voxel_engine.request_voxel_edit_with_cause(
                        destination,
                        self.selected_block,
                        EDIT_CAUSE_PLAYER,
                    );
                    self.stats_edits += 1;
                }
            }
        } else if button_index == 1 {
            let _zone = vox_tracy::zone_span("gameplay_remove_block");
            let hit = self.target;
            if hit.result != PhysicsRayResult::Hit {
                self.stats_noop += 1;
                return;
            }
            let target_block_id = voxel_engine
                .voxel_get(hit.voxel)
                .map_or(0, |sample| u32::from(sample.block_id));
            let verdict = guard_break(BeforeBlockBreakEvent {
                x: hit.voxel[0],
                y: hit.voxel[1],
                z: hit.voxel[2],
                target_block_id,
                cause: EDIT_CAUSE_PLAYER,
                flags: 0,
                reserved: 0,
                padding: 0,
                actor_entity_bits,
            });
            match verdict.action {
                GUARD_DENY => {
                    self.stats_noop += 1;
                }
                GUARD_REPLACE => {
                    voxel_engine.request_voxel_edit_with_cause(
                        hit.voxel,
                        verdict.replacement_block_id,
                        EDIT_CAUSE_PLAYER,
                    );
                    self.stats_edits += 1;
                }
                GUARD_ALLOW | _ => {
                    info!("Remove: voxel={:?}", hit.voxel);
                    voxel_engine.request_voxel_edit_with_cause(hit.voxel, 0, EDIT_CAUSE_PLAYER);
                    self.stats_edits += 1;
                }
            }
        }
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

#[cfg(test)]
fn cycled_block(block_names: &[String], selected_block: u32, direction: i32) -> u32 {
    let available: Vec<u32> = block_names
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, name)| !name.is_empty())
        .map(|(block_id, _)| block_id as u32)
        .collect();
    let (Some(&first), Some(&last)) = (available.first(), available.last()) else {
        return 1;
    };
    let mut selected = selected_block;
    for _ in 0..direction.unsigned_abs() {
        selected = if direction > 0 {
            let next = available.partition_point(|&block_id| block_id <= selected);
            available.get(next).copied().unwrap_or(first)
        } else {
            let position = available.partition_point(|&block_id| block_id < selected);
            position
                .checked_sub(1)
                .map_or(last, |previous| available[previous])
        };
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gameplay_cycle_skips_block_ids_without_content() {
        let names = ["core:air", "a", "", "", "b", "c", ""].map(str::to_string);
        assert_eq!(cycled_block(&names, 1, 1), 4);
        assert_eq!(cycled_block(&names, 1, 2), 5);
        assert_eq!(cycled_block(&names, 5, 1), 1);
        assert_eq!(cycled_block(&names, 4, -1), 1);
        assert_eq!(cycled_block(&names, 1, -1), 5);
        assert_eq!(cycled_block(&names, 3, 1), 4);
        assert_eq!(cycled_block(&[], 9, 1), 1);
    }
}
