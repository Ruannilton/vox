use std::collections::HashMap;
use std::f32::consts::TAU;

const TREE_MAX_OFFSET_XZ: i32 = 15;
const TREE_MIN_OFFSET_Y: i32 = -4;
const TREE_MAX_OFFSET_Y: i32 = 34;
const TREE_GOLDEN_ANGLE: f32 = 2.39996323;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct EmittedVoxel {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block_id: u16,
    pub padding: u16,
}

struct TreeRng {
    state: u32,
}

#[link(wasm_import_module = "env")]
extern "C" {
    fn host_palette_block(key_ptr: *const u8, key_len: i32) -> u32;
    fn host_param(key_ptr: *const u8, key_len: i32, default_value: f32) -> f32;
    fn host_emit_voxels_batch(ptr: *const EmittedVoxel, count: i32);
}

fn palette_block(key: &str) -> u16 {
    unsafe { host_palette_block(key.as_ptr(), key.len() as i32) as u16 }
}

fn param(key: &str, default_value: f32) -> f32 {
    unsafe { host_param(key.as_ptr(), key.len() as i32, default_value) }
}

#[no_mangle]
pub extern "C" fn mod_on_generate(
    instance_seed: u32,
    rotation_yaw: u32,
    _anchor_x: i32,
    _anchor_y: i32,
    _anchor_z: i32,
) {
    let log_block_id = palette_block("log");
    let leaves_block_id = palette_block("leaves");
    if log_block_id == 0 || leaves_block_id == 0 {
        return;
    }

    let min_radius = (param("min_trunk_radius", 1.0).round() as i32).clamp(1, 3);
    let max_radius = (param("max_trunk_radius", 3.0).round() as i32).clamp(min_radius, 3);
    let min_height = (param("min_height", 10.0).round() as i32).clamp(6, 30);
    let max_height = (param("max_height", 26.0).round() as i32).clamp(min_height, 30);
    let root_chance = param("root_chance", 0.55).clamp(0.0, 1.0);
    let min_branches = (param("min_branches", 2.0).round() as i32).clamp(1, 10);
    let max_branches = (param("max_branches", 7.0).round() as i32).clamp(min_branches, 10);
    let base_leaf_radius = (param("leaf_cluster_radius", 3.0).round() as i32).clamp(2, 5);

    let mut rng = tree_rng_init(instance_seed ^ rotation_yaw.wrapping_mul(0x9E37_79B9));

    let trunk_radius = tree_rng_range_i32(&mut rng, min_radius, max_radius);
    let height_span = (max_height - min_height).max(1);
    let mut tier_low = min_height + ((trunk_radius - 1) * height_span) / 3;
    let mut tier_high = (min_height + (trunk_radius * height_span) / 3 + 2).min(max_height);
    if tier_low > tier_high {
        tier_low = min_height;
        tier_high = max_height;
    }
    let trunk_height = tree_rng_range_i32(&mut rng, tier_low, tier_high);

    let has_roots = tree_rng_float01(&mut rng) < root_chance;
    let branch_bonus = trunk_radius - 1;
    let branch_low = (min_branches + branch_bonus).min(max_branches);
    let branch_count = tree_rng_range_i32(&mut rng, branch_low, max_branches);

    let mut lean_x = 0.0f32;
    let mut lean_z = 0.0f32;
    if trunk_height >= 12 && tree_rng_float01(&mut rng) < 0.65 {
        let lean_angle = tree_rng_float01(&mut rng) * TAU;
        let lean_strength = tree_rng_float01(&mut rng) * 0.14;
        lean_x = lean_angle.cos() * lean_strength;
        lean_z = lean_angle.sin() * lean_strength;
    }

    let mut voxel_map: HashMap<[i32; 3], u16> = HashMap::with_capacity(512);

    for y in -1..=trunk_height {
        let progress = (y.max(0) as f32) / (trunk_height.max(1) as f32);
        let center_x = (lean_x * (y.max(0) as f32)).round() as i32;
        let center_z = (lean_z * (y.max(0) as f32)).round() as i32;
        let current_radius = tree_trunk_radius_at_height(trunk_radius, progress);
        tree_paint_disk(
            &mut voxel_map,
            center_x,
            y,
            center_z,
            current_radius,
            log_block_id,
            true,
        );
    }

    if has_roots {
        let root_count = tree_rng_range_i32(&mut rng, 3, 4 + trunk_radius);
        let base_angle = tree_rng_float01(&mut rng) * TAU;
        for root_index in 0..root_count {
            let angle = base_angle
                + (root_index as f32) * (TAU / (root_count as f32))
                + (tree_rng_float01(&mut rng) - 0.5) * 0.45;
            let root_length = (trunk_radius + tree_rng_range_i32(&mut rng, 2, 4)) as f32;
            let root_start_y = tree_rng_range_i32(&mut rng, 1, 2) as f32;
            let root_end_y = tree_rng_range_i32(&mut rng, -3, -1) as f32;
            let dir_x = angle.cos();
            let dir_z = angle.sin();
            let steps = (root_length * 2.0).ceil() as i32;
            for step in 0..=steps {
                let t = (step as f32) / (steps.max(1) as f32);
                let rx = (dir_x * root_length * t).round() as i32;
                let rz = (dir_z * root_length * t).round() as i32;
                let ry = (root_start_y * (1.0 - t) * (1.0 - t) + root_end_y * t).round() as i32;
                tree_set_voxel(&mut voxel_map, [rx, ry, rz], log_block_id, true);
                if trunk_radius >= 2 && t < 0.6 {
                    tree_set_voxel(&mut voxel_map, [rx, ry - 1, rz], log_block_id, true);
                }
            }
        }
    }

    let base_branch_angle = tree_rng_float01(&mut rng) * TAU;
    for branch_index in 0..branch_count {
        let height_fraction = 0.45
            + 0.40 * ((branch_index as f32) / (branch_count.max(1) as f32))
            + tree_rng_float01(&mut rng) * 0.12;
        let start_y = ((trunk_height as f32) * height_fraction)
            .round()
            .clamp(4.0, (trunk_height - 1) as f32) as i32;
        let start_x = (lean_x * (start_y as f32)).round() as i32;
        let start_z = (lean_z * (start_y as f32)).round() as i32;

        let azimuth = base_branch_angle
            + (branch_index as f32) * TREE_GOLDEN_ANGLE
            + (tree_rng_float01(&mut rng) - 0.5) * 0.35;
        let horizontal_length =
            tree_rng_range_i32(&mut rng, 3 + trunk_radius / 2, 5 + trunk_radius) as f32;
        let vertical_rise = tree_rng_range_i32(&mut rng, 2, 4 + trunk_radius / 2) as f32;

        let end_x = start_x + (azimuth.cos() * horizontal_length).round() as i32;
        let end_y = start_y + vertical_rise.round() as i32;
        let end_z = start_z + (azimuth.sin() * horizontal_length).round() as i32;

        let branch_thick = trunk_radius >= 3 && branch_index < branch_count / 2;
        tree_paint_branch(
            &mut voxel_map,
            [start_x, start_y, start_z],
            [end_x, end_y, end_z],
            log_block_id,
            branch_thick,
        );

        let cluster_radius = (base_leaf_radius + tree_rng_range_i32(&mut rng, -1, 1)).clamp(2, 4);
        tree_paint_leaf_canopy(
            &mut voxel_map,
            [end_x, end_y + 1, end_z],
            cluster_radius,
            leaves_block_id,
            &mut rng,
        );
    }

    let top_x = (lean_x * (trunk_height as f32)).round() as i32;
    let top_z = (lean_z * (trunk_height as f32)).round() as i32;
    let crown_radius = (base_leaf_radius + trunk_radius / 2).clamp(2, 5);
    tree_paint_leaf_canopy(
        &mut voxel_map,
        [top_x, trunk_height + 1, top_z],
        crown_radius,
        leaves_block_id,
        &mut rng,
    );

    let mut batch = Vec::with_capacity(voxel_map.len());
    for (relative_position, block_id) in voxel_map {
        batch.push(EmittedVoxel {
            x: relative_position[0],
            y: relative_position[1],
            z: relative_position[2],
            block_id,
            padding: 0,
        });
    }
    if !batch.is_empty() {
        unsafe {
            host_emit_voxels_batch(batch.as_ptr(), batch.len() as i32);
        }
    }
}

fn tree_rng_init(seed: u32) -> TreeRng {
    let initial = seed ^ 0x6D2B_79F5;
    TreeRng {
        state: if initial == 0 { 0xA341_316C } else { initial },
    }
}

fn tree_rng_next_u32(rng: &mut TreeRng) -> u32 {
    let mut x = rng.state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    rng.state = x;
    x
}

fn tree_rng_float01(rng: &mut TreeRng) -> f32 {
    ((tree_rng_next_u32(rng) & 0x00FF_FFFF) as f32) / (0x0100_0000u32 as f32)
}

fn tree_rng_range_i32(rng: &mut TreeRng, low: i32, high: i32) -> i32 {
    if high <= low {
        return low;
    }
    let span = (high - low + 1) as u32;
    low + (tree_rng_next_u32(rng) % span) as i32
}

fn tree_trunk_radius_at_height(base_radius: i32, progress: f32) -> i32 {
    if base_radius <= 1 {
        return 1;
    }
    if base_radius == 2 {
        return if progress > 0.72 { 1 } else { 2 };
    }
    if progress > 0.78 {
        1
    } else if progress > 0.42 {
        2
    } else {
        3
    }
}

fn tree_set_voxel(
    voxel_map: &mut HashMap<[i32; 3], u16>,
    relative_position: [i32; 3],
    block_id: u16,
    overwrite: bool,
) {
    if relative_position[0] < -TREE_MAX_OFFSET_XZ || relative_position[0] > TREE_MAX_OFFSET_XZ {
        return;
    }
    if relative_position[2] < -TREE_MAX_OFFSET_XZ || relative_position[2] > TREE_MAX_OFFSET_XZ {
        return;
    }
    if relative_position[1] < TREE_MIN_OFFSET_Y || relative_position[1] > TREE_MAX_OFFSET_Y {
        return;
    }
    if !overwrite && voxel_map.contains_key(&relative_position) {
        return;
    }
    voxel_map.insert(relative_position, block_id);
}

fn tree_paint_disk(
    voxel_map: &mut HashMap<[i32; 3], u16>,
    center_x: i32,
    y: i32,
    center_z: i32,
    radius: i32,
    block_id: u16,
    overwrite: bool,
) {
    if radius <= 1 {
        tree_set_voxel(voxel_map, [center_x, y, center_z], block_id, overwrite);
        return;
    }
    let radius_limit = ((radius - 1) as f32) + 0.45;
    let limit_sq = radius_limit * radius_limit;
    let span = radius - 1;
    for dx in -span..=span {
        for dz in -span..=span {
            let dist_sq = (dx * dx + dz * dz) as f32;
            if dist_sq <= limit_sq {
                tree_set_voxel(
                    voxel_map,
                    [center_x + dx, y, center_z + dz],
                    block_id,
                    overwrite,
                );
            }
        }
    }
}

fn tree_paint_branch(
    voxel_map: &mut HashMap<[i32; 3], u16>,
    start: [i32; 3],
    end: [i32; 3],
    log_block_id: u16,
    thick: bool,
) {
    let delta = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let steps = delta[0].abs().max(delta[1].abs()).max(delta[2].abs());
    if steps <= 0 {
        tree_set_voxel(voxel_map, start, log_block_id, true);
        return;
    }
    for step in 0..=steps {
        let t = (step as f32) / (steps as f32);
        let position = [
            start[0] + ((delta[0] as f32) * t).round() as i32,
            start[1] + ((delta[1] as f32) * t).round() as i32,
            start[2] + ((delta[2] as f32) * t).round() as i32,
        ];
        tree_set_voxel(voxel_map, position, log_block_id, true);
        if thick && t < 0.55 {
            tree_set_voxel(
                voxel_map,
                [position[0], position[1] - 1, position[2]],
                log_block_id,
                true,
            );
        }
    }
}

fn tree_paint_leaf_canopy(
    voxel_map: &mut HashMap<[i32; 3], u16>,
    center: [i32; 3],
    radius: i32,
    leaves_block_id: u16,
    rng: &mut TreeRng,
) {
    let height_radius = (radius - 1).max(1);
    for dy in -1..=height_radius {
        let layer_radius = if dy == -1 || dy == height_radius {
            (radius - 1).max(1)
        } else {
            radius
        };
        let limit_sq = ((layer_radius * layer_radius) as f32) + 0.5;
        for dx in -layer_radius..=layer_radius {
            for dz in -layer_radius..=layer_radius {
                let dist_sq = (dx * dx + dz * dz) as f32;
                if dist_sq > limit_sq {
                    continue;
                }
                if dist_sq > limit_sq - 1.2 && tree_rng_float01(rng) < 0.35 {
                    continue;
                }
                tree_set_voxel(
                    voxel_map,
                    [center[0] + dx, center[1] + dy, center[2] + dz],
                    leaves_block_id,
                    false,
                );
            }
        }
    }
}
