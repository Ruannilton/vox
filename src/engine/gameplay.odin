package engine

import "core:log"
import "core:math"
import "vendor:glfw"

TARGET_HIGHLIGHT_TINT :: 1.4
GAMEPLAY_REACH_DISTANCE :: f32(12.0)
JUMP_HEIGHT_VOXELS :: f32(1.5)

TargetHighlight :: struct {
	target_voxel: [3]i32,
	target_valid: u32,
}

#assert(size_of(TargetHighlight) == 16)

GameplayManager :: struct {
	target:               PhysicsRayHit,
	stats_target_hit:     u64,
	stats_target_miss:    u64,
	stats_target_unknown: u64,
	stats_edits:          u64,
	stats_noop:           u64,
	stats_jumps:          u64,
	stats_jumps_rejected: u64,
	stats_jumps_logged:   u64,
}

selected_block: u32 = 1

gameplay_init :: proc(voxel_engine: ^VoxelEngine) {
	voxel_engine.gameplay = GameplayManager{}
}

gameplay_destroy :: proc(voxel_engine: ^VoxelEngine) {}

gameplay_update_target :: proc(voxel_engine: ^VoxelEngine, frame_index: u32, origin: [3]f32, direction: [3]f32) {
	ZoneN("gameplay_target_update")
	voxel_engine.gameplay.target = physics_raycast(voxel_engine, origin, direction, GAMEPLAY_REACH_DISTANCE)
	slot := voxel_gpu.target_highlight_ubo_mapped[frame_index * u32(voxel_gpu.target_highlight_alignment):]
	slot_pointer := cast(^TargetHighlight)&slot[0]
	highlight: TargetHighlight
	switch voxel_engine.gameplay.target.result {
	case .HIT:
		highlight.target_voxel = voxel_engine.gameplay.target.voxel
		highlight.target_valid = 1
		voxel_engine.gameplay.stats_target_hit += 1
	case .MISS:
		voxel_engine.gameplay.stats_target_miss += 1
	case .UNKNOWN:
		voxel_engine.gameplay.stats_target_unknown += 1
	}
	slot_pointer^ = highlight
}

gameplay_update :: proc(voxel_engine: ^VoxelEngine) {
	if events_is_pressed(glfw.KEY_TAB) && !ui_hud_capture_keyboard() do gameplay_cycle_selected_block(1)
	multiblock_gameplay_update(voxel_engine)
}

gameplay_on_scroll :: proc(offset_y: f64) {
	if offset_y > 0 {
		gameplay_cycle_selected_block(1)
	} else if offset_y < 0 {
		gameplay_cycle_selected_block(-1)
	}
}

@(private="file")
gameplay_cycle_selected_block :: proc(direction: i32) {
	max_block_id: i32 = 1
	if voxel_assets.loaded && len(voxel_assets.block_names) > 1 {
		for index := len(voxel_assets.block_names) - 1; index >= 1; index -= 1 {
			if voxel_assets.block_names[index] != "" {
				max_block_id = i32(index)
				break
			}
		}
	}
	next_id := i32(selected_block) + direction
	if next_id > max_block_id {
		next_id = 1
	} else if next_id < 1 {
		next_id = max_block_id
	}
	selected_block = u32(next_id)
}

gameplay_clear_target :: proc(voxel_engine: ^VoxelEngine) {
	voxel_engine.gameplay.target = {}
}

gameplay_mouse_press :: proc(voxel_engine: ^VoxelEngine, button_index: i32, player_body_handle: PhysicsHandle) {
	if button_index == 0 {
		ZoneN("gameplay_place_block")
		hit := voxel_engine.gameplay.target
		zero_normal := hit.normal == [3]i32{0, 0, 0}
		if hit.result != .HIT || zero_normal {
			voxel_engine.gameplay.stats_noop += 1
			return
		}
		unit_axes_count := 0
		for component in hit.normal do if component != 0 do unit_axes_count += 1
		if unit_axes_count != 1 {
			voxel_engine.gameplay.stats_noop += 1
			return
		}
		destination_coordinate := hit.voxel + hit.normal
		sample, is_known := voxel_get(voxel_engine, destination_coordinate)
		if !is_known || block_is_blocking(u32(sample.block_id)) {
			voxel_engine.gameplay.stats_noop += 1
			return
		}

		player_snapshot := physics_body_snapshot(voxel_engine, player_body_handle)
		if player_snapshot.size.x > 0 && gameplay_aabb_intersects_voxel(player_snapshot.position, player_snapshot.size, destination_coordinate) {
			voxel_engine.gameplay.stats_noop += 1
			return
		}
		log.infof("VS-20 CONSTRUÇÃO place: voxel={} normal={} dest={} id={}", hit.voxel, hit.normal, destination_coordinate, selected_block)
		ve_request_voxel_edit(voxel_engine, destination_coordinate, selected_block)
		voxel_engine.gameplay.stats_edits += 1
	} else if button_index == 1 {
		ZoneN("gameplay_remove_block")
		hit := voxel_engine.gameplay.target
		if hit.result != .HIT {
			voxel_engine.gameplay.stats_noop += 1
			return
		}
		log.infof("VS-20 CONSTRUÇÃO remove: voxel={}", hit.voxel)
		ve_request_voxel_edit(voxel_engine, hit.voxel, 0)
		voxel_engine.gameplay.stats_edits += 1
	}
}

gameplay_jump :: proc(voxel_engine: ^VoxelEngine, player_body_handle: PhysicsHandle) {
	ZoneN("gameplay_jump")
	snapshot := physics_body_snapshot(voxel_engine, player_body_handle)
	if snapshot.size.x <= 0 || !snapshot.grounded || snapshot.frozen {
		voxel_engine.gameplay.stats_jumps_rejected += 1
		log.info("VS-20 PULO rejeitado (no ar/congelado)")
		return
	}
	voxel_engine.gameplay.stats_jumps += 1
	physics_command_jump(voxel_engine, player_body_handle)
}

gameplay_aabb_intersects_voxel :: proc "contextless" (body_minimum: [3]f32, body_size: [3]f32, voxel_coordinate: [3]i32) -> bool {
	for axis in 0 ..= 2 {
		if body_minimum[axis] + body_size[axis] <= f32(voxel_coordinate[axis]) do return false
		if f32(voxel_coordinate[axis]) + 1.0 <= body_minimum[axis] do return false
	}
	return true
}
