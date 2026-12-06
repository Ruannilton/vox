package engine

import "core:math"

TREE_MAX_OFFSET_XZ :: i32(15)
TREE_MIN_OFFSET_Y :: i32(-4)
TREE_MAX_OFFSET_Y :: i32(34)
TREE_GOLDEN_ANGLE :: f32(2.39996323)

TreeRng :: struct {
	state: u32,
}

structure_tree_register :: proc(voxel_engine: ^VoxelEngine) {
	multiblock_register_handler(
		voxel_engine,
		"core:procedural_tree",
		StructureHandler {
			on_generate = structure_tree_generate,
		},
	)
}

structure_tree_generate :: proc(ctx: ^MultiblockContext) {
	log_block_id, has_log := multiblock_palette_block(ctx.definition_index, "log")
	leaves_block_id, has_leaves := multiblock_palette_block(ctx.definition_index, "leaves")
	if !has_log || !has_leaves || log_block_id == 0 || leaves_block_id == 0 do return

	min_radius := clamp(i32(math.round(multiblock_param(ctx.definition_index, "min_trunk_radius", 1.0))), 1, 3)
	max_radius := clamp(i32(math.round(multiblock_param(ctx.definition_index, "max_trunk_radius", 3.0))), min_radius, 3)
	min_height := clamp(i32(math.round(multiblock_param(ctx.definition_index, "min_height", 10.0))), 6, 30)
	max_height := clamp(i32(math.round(multiblock_param(ctx.definition_index, "max_height", 26.0))), min_height, 30)
	root_chance := clamp(multiblock_param(ctx.definition_index, "root_chance", 0.55), f32(0.0), f32(1.0))
	min_branches := clamp(i32(math.round(multiblock_param(ctx.definition_index, "min_branches", 2.0))), 1, 10)
	max_branches := clamp(i32(math.round(multiblock_param(ctx.definition_index, "max_branches", 7.0))), min_branches, 10)
	base_leaf_radius := clamp(i32(math.round(multiblock_param(ctx.definition_index, "leaf_cluster_radius", 3.0))), 2, 5)

	rng := tree_rng_init(ctx.instance_seed ~ (ctx.rotation_yaw * u32(0x9E3779B9)))

	trunk_radius := tree_rng_range_i32(&rng, min_radius, max_radius)
	height_span := max(max_height - min_height, 1)
	tier_low := min_height + ((trunk_radius - 1) * height_span) / 3
	tier_high := min(min_height + (trunk_radius * height_span) / 3 + 2, max_height)
	if tier_low > tier_high {
		tier_low = min_height
		tier_high = max_height
	}
	trunk_height := tree_rng_range_i32(&rng, tier_low, tier_high)

	has_roots := tree_rng_float01(&rng) < root_chance
	branch_bonus := trunk_radius - 1
	branch_low := min(min_branches + branch_bonus, max_branches)
	branch_count := tree_rng_range_i32(&rng, branch_low, max_branches)

	lean_x := f32(0.0)
	lean_z := f32(0.0)
	if trunk_height >= 12 && tree_rng_float01(&rng) < 0.65 {
		lean_angle := tree_rng_float01(&rng) * f32(math.TAU)
		lean_strength := tree_rng_float01(&rng) * 0.14
		lean_x = math.cos(lean_angle) * lean_strength
		lean_z = math.sin(lean_angle) * lean_strength
	}

	voxel_map := make(map[[3]i32]u16, 512, context.temp_allocator)

	trunk_start_y: i32 = -1
	for y in trunk_start_y ..= trunk_height {
		progress := f32(max(y, 0)) / f32(max(trunk_height, 1))
		center_x := i32(math.round(lean_x * f32(max(y, 0))))
		center_z := i32(math.round(lean_z * f32(max(y, 0))))
		current_radius := tree_trunk_radius_at_height(trunk_radius, y, progress)
		tree_paint_disk(&voxel_map, center_x, y, center_z, current_radius, log_block_id, true)
	}

	if has_roots {
		root_count := tree_rng_range_i32(&rng, 3, 4 + trunk_radius)
		base_angle := tree_rng_float01(&rng) * f32(math.TAU)
		for root_index in 0 ..< root_count {
			angle := base_angle + f32(root_index) * (f32(math.TAU) / f32(root_count)) + (tree_rng_float01(&rng) - 0.5) * 0.45
			root_length := f32(trunk_radius + tree_rng_range_i32(&rng, 2, 4))
			root_start_y := f32(tree_rng_range_i32(&rng, 1, 2))
			root_end_y := f32(tree_rng_range_i32(&rng, -3, -1))
			dir_x := math.cos(angle)
			dir_z := math.sin(angle)
			steps := i32(math.ceil(root_length * 2.0))
			for step in 0 ..= steps {
				t := f32(step) / f32(max(steps, 1))
				rx := i32(math.round(dir_x * root_length * t))
				rz := i32(math.round(dir_z * root_length * t))
				ry := i32(math.round(root_start_y * (1.0 - t) * (1.0 - t) + root_end_y * t))
				tree_set_voxel(&voxel_map, {rx, ry, rz}, log_block_id, true)
				if trunk_radius >= 2 && t < 0.6 {
					tree_set_voxel(&voxel_map, {rx, ry - 1, rz}, log_block_id, true)
				}
			}
		}
	}

	base_branch_angle := tree_rng_float01(&rng) * f32(math.TAU)
	for branch_index in 0 ..< branch_count {
		height_fraction := 0.45 + 0.40 * (f32(branch_index) / f32(max(branch_count, 1))) + tree_rng_float01(&rng) * 0.12
		start_y := clamp(i32(math.round(f32(trunk_height) * height_fraction)), 4, trunk_height - 1)
		start_x := i32(math.round(lean_x * f32(start_y)))
		start_z := i32(math.round(lean_z * f32(start_y)))

		azimuth := base_branch_angle + f32(branch_index) * TREE_GOLDEN_ANGLE + (tree_rng_float01(&rng) - 0.5) * 0.35
		horizontal_length := f32(tree_rng_range_i32(&rng, 3 + trunk_radius / 2, 5 + trunk_radius))
		vertical_rise := f32(tree_rng_range_i32(&rng, 2, 4 + trunk_radius / 2))

		end_x := start_x + i32(math.round(math.cos(azimuth) * horizontal_length))
		end_y := start_y + i32(math.round(vertical_rise))
		end_z := start_z + i32(math.round(math.sin(azimuth) * horizontal_length))

		branch_thick := trunk_radius >= 3 && branch_index < branch_count / 2
		tree_paint_branch(&voxel_map, {start_x, start_y, start_z}, {end_x, end_y, end_z}, log_block_id, branch_thick)

		cluster_radius := clamp(base_leaf_radius + tree_rng_range_i32(&rng, -1, 1), 2, 4)
		tree_paint_leaf_canopy(&voxel_map, {end_x, end_y + 1, end_z}, cluster_radius, leaves_block_id, &rng)
	}

	top_x := i32(math.round(lean_x * f32(trunk_height)))
	top_z := i32(math.round(lean_z * f32(trunk_height)))
	crown_radius := clamp(base_leaf_radius + trunk_radius / 2, 2, 5)
	tree_paint_leaf_canopy(&voxel_map, {top_x, trunk_height + 1, top_z}, crown_radius, leaves_block_id, &rng)

	for relative_pos, block_id in voxel_map {
		multiblock_emit_voxel(ctx, relative_pos, block_id)
	}
}

@(private="file")
tree_rng_init :: proc "contextless" (seed: u32) -> TreeRng {
	initial := seed ~ u32(0x6D2B79F5)
	if initial == 0 {
		initial = u32(0xA341316C)
	}
	return TreeRng{state = initial}
}

@(private="file")
tree_rng_next_u32 :: proc "contextless" (rng: ^TreeRng) -> u32 {
	x := rng.state
	x ~= x << 13
	x ~= x >> 17
	x ~= x << 5
	rng.state = x
	return x
}

@(private="file")
tree_rng_float01 :: proc "contextless" (rng: ^TreeRng) -> f32 {
	return f32(tree_rng_next_u32(rng) & 0x00FFFFFF) / f32(0x01000000)
}

@(private="file")
tree_rng_range_i32 :: proc "contextless" (rng: ^TreeRng, low: i32, high: i32) -> i32 {
	if high <= low do return low
	span := u32(high - low + 1)
	return low + i32(tree_rng_next_u32(rng) % span)
}

@(private="file")
tree_trunk_radius_at_height :: proc "contextless" (base_radius: i32, y: i32, progress: f32) -> i32 {
	if base_radius <= 1 do return 1
	if base_radius == 2 {
		if progress > 0.72 do return 1
		return 2
	}
	if progress > 0.78 do return 1
	if progress > 0.42 do return 2
	return 3
}

@(private="file")
tree_set_voxel :: proc(
	voxel_map: ^map[[3]i32]u16,
	relative_pos: [3]i32,
	block_id: u16,
	overwrite: bool,
) {
	if relative_pos.x < -TREE_MAX_OFFSET_XZ || relative_pos.x > TREE_MAX_OFFSET_XZ do return
	if relative_pos.z < -TREE_MAX_OFFSET_XZ || relative_pos.z > TREE_MAX_OFFSET_XZ do return
	if relative_pos.y < TREE_MIN_OFFSET_Y || relative_pos.y > TREE_MAX_OFFSET_Y do return
	if !overwrite {
		if _, exists := voxel_map^[relative_pos]; exists do return
	}
	voxel_map^[relative_pos] = block_id
}

@(private="file")
tree_paint_disk :: proc(
	voxel_map: ^map[[3]i32]u16,
	center_x: i32,
	y: i32,
	center_z: i32,
	radius: i32,
	block_id: u16,
	overwrite: bool,
) {
	if radius <= 1 {
		tree_set_voxel(voxel_map, {center_x, y, center_z}, block_id, overwrite)
		return
	}
	radius_limit_sq := f32(radius - 1) + 0.45
	limit_sq := radius_limit_sq * radius_limit_sq
	span := radius - 1
	for dx in -span ..= span {
		for dz in -span ..= span {
			dist_sq := f32(dx * dx + dz * dz)
			if dist_sq <= limit_sq {
				tree_set_voxel(voxel_map, {center_x + dx, y, center_z + dz}, block_id, overwrite)
			}
		}
	}
}

@(private="file")
tree_paint_branch :: proc(
	voxel_map: ^map[[3]i32]u16,
	start: [3]i32,
	end: [3]i32,
	log_block_id: u16,
	thick: bool,
) {
	delta := end - start
	steps := max(abs(delta.x), max(abs(delta.y), abs(delta.z)))
	if steps <= 0 {
		tree_set_voxel(voxel_map, start, log_block_id, true)
		return
	}
	for step in 0 ..= steps {
		t := f32(step) / f32(steps)
		pos := [3]i32 {
			start.x + i32(math.round(f32(delta.x) * t)),
			start.y + i32(math.round(f32(delta.y) * t)),
			start.z + i32(math.round(f32(delta.z) * t)),
		}
		tree_set_voxel(voxel_map, pos, log_block_id, true)
		if thick && t < 0.55 {
			tree_set_voxel(voxel_map, pos + {0, -1, 0}, log_block_id, true)
		}
	}
}

@(private="file")
tree_paint_leaf_canopy :: proc(
	voxel_map: ^map[[3]i32]u16,
	center: [3]i32,
	radius: i32,
	leaves_block_id: u16,
	rng: ^TreeRng,
) {
	height_radius := max(radius - 1, 1)
	for dy in -1 ..= height_radius {
		layer_radius := radius
		if dy == -1 {
			layer_radius = max(radius - 1, 1)
		} else if dy == height_radius {
			layer_radius = max(radius - 1, 1)
		}
		limit_sq := f32(layer_radius * layer_radius) + 0.5
		for dx in -layer_radius ..= layer_radius {
			for dz in -layer_radius ..= layer_radius {
				dist_sq := f32(dx * dx + dz * dz)
				if dist_sq > limit_sq do continue
				if dist_sq > limit_sq - 1.2 && tree_rng_float01(rng) < 0.35 do continue
				tree_set_voxel(voxel_map, center + {dx, dy, dz}, leaves_block_id, false)
			}
		}
	}
}
