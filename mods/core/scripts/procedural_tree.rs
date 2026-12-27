use std::f32::consts::{PI, TAU};

const HARD_MAX_OFFSET_XZ: i32 = 15;
const HARD_MIN_OFFSET_Y: i32 = -4;
const HARD_MAX_OFFSET_Y: i32 = 34;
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

impl TreeRng {
    fn new(seed: u32) -> Self {
        let initial = seed ^ 0x6D2B_79F5;
        Self {
            state: if initial == 0 { 0xA341_316C } else { initial },
        }
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x
    }

    fn float01(&mut self) -> f32 {
        ((self.next_u32() & 0x00FF_FFFF) as f32) / (0x0100_0000u32 as f32)
    }

    fn range_f32(&mut self, low: f32, high: f32) -> f32 {
        if high <= low {
            return low;
        }
        low + self.float01() * (high - low)
    }

    fn range_i32(&mut self, low: i32, high: i32) -> i32 {
        if high <= low {
            return low;
        }
        let span = (high - low + 1) as u32;
        low + (self.next_u32() % span) as i32
    }
}

struct TreeCanvas {
    grid: Vec<u16>,
    occupied: Vec<u32>,
    size_x: usize,
    size_z: usize,
    log_id: u16,
    leaves_id: u16,
    vine_id: u16,
    max_xz: i32,
    min_y: i32,
    max_y: i32,
    rng: TreeRng,
}

impl TreeCanvas {
    fn index_of(&self, pos: [i32; 3]) -> Option<usize> {
        if pos[0] < -self.max_xz || pos[0] > self.max_xz {
            return None;
        }
        if pos[2] < -self.max_xz || pos[2] > self.max_xz {
            return None;
        }
        if pos[1] < self.min_y || pos[1] > self.max_y {
            return None;
        }
        let ix = (pos[0] + self.max_xz) as usize;
        let iy = (pos[1] - self.min_y) as usize;
        let iz = (pos[2] + self.max_xz) as usize;
        Some((iy * self.size_z + iz) * self.size_x + ix)
    }

    fn has(&self, pos: [i32; 3]) -> bool {
        match self.index_of(pos) {
            Some(idx) => self.grid[idx] != 0,
            None => false,
        }
    }

    fn set(&mut self, pos: [i32; 3], block_id: u16, overwrite: bool) {
        if block_id == 0 {
            return;
        }
        let Some(idx) = self.index_of(pos) else {
            return;
        };
        let cell = &mut self.grid[idx];
        if !overwrite && *cell != 0 {
            return;
        }
        if *cell == 0 {
            self.occupied.push(idx as u32);
        }
        *cell = block_id;
    }

    fn paint_disk(
        &mut self,
        cx: i32,
        y: i32,
        cz: i32,
        radius: i32,
        block_id: u16,
        overwrite: bool,
    ) {
        if radius <= 1 {
            self.set([cx, y, cz], block_id, overwrite);
            return;
        }
        let radius_limit = ((radius - 1) as f32) + 0.45;
        let limit_sq = radius_limit * radius_limit;
        let span = radius - 1;
        for dx in -span..=span {
            for dz in -span..=span {
                let dist_sq = (dx * dx + dz * dz) as f32;
                if dist_sq <= limit_sq {
                    self.set([cx + dx, y, cz + dz], block_id, overwrite);
                }
            }
        }
    }

    fn paint_bezier_branch(
        &mut self,
        p0: [f32; 3],
        p1: [f32; 3],
        p2: [f32; 3],
        block_id: u16,
        thick: bool,
        overwrite: bool,
    ) {
        if !is_finite3(p0) || !is_finite3(p1) || !is_finite3(p2) {
            return;
        }
        let span = chebyshev3(p0, p1) + chebyshev3(p1, p2);
        let steps = safe_clamp((span * 1.25).ceil(), 1.0, 48.0) as i32;
        let inv_steps = 1.0 / (steps as f32);

        for step in 0..=steps {
            let t = (step as f32) * inv_steps;
            let omt = 1.0 - t;
            let w0 = omt * omt;
            let w1 = 2.0 * omt * t;
            let w2 = t * t;
            let x = safe_round_i32(w0 * p0[0] + w1 * p1[0] + w2 * p2[0]);
            let y = safe_round_i32(w0 * p0[1] + w1 * p1[1] + w2 * p2[1]);
            let z = safe_round_i32(w0 * p0[2] + w1 * p1[2] + w2 * p2[2]);
            self.set([x, y, z], block_id, overwrite);
            if thick && t < 0.55 {
                self.set([x, y - 1, z], block_id, overwrite);
            }
        }
    }

    fn paint_ellipsoid_canopy(
        &mut self,
        center: [i32; 3],
        rx: f32,
        ry: f32,
        rz: f32,
        sparsity: f32,
        bottom_ratio: f32,
    ) {
        let rx = safe_clamp(rx, 0.5, 8.0);
        let ry = safe_clamp(ry, 0.5, 8.0);
        let rz = safe_clamp(rz, 0.5, 8.0);
        let irx = rx.ceil() as i32;
        let iry = ry.ceil() as i32;
        let irz = rz.ceil() as i32;
        let min_dy = if !bottom_ratio.is_finite() || bottom_ratio <= 0.0 {
            0
        } else {
            -((ry * safe_clamp(bottom_ratio, 0.0, 1.0)).ceil() as i32).max(1)
        };
        let inv_rx = 1.0 / rx;
        let inv_ry = 1.0 / ry;
        let inv_rz = 1.0 / rz;

        for dy in min_dy..=iry {
            let ny = (dy as f32) * inv_ry;
            for dx in -irx..=irx {
                let nx = (dx as f32) * inv_rx;
                for dz in -irz..=irz {
                    let nz = (dz as f32) * inv_rz;
                    let d2 = nx * nx + ny * ny + nz * nz;
                    if d2 > 1.05 {
                        continue;
                    }
                    if d2 > 0.64 && self.rng.float01() < sparsity {
                        continue;
                    }
                    self.set(
                        [center[0] + dx, center[1] + dy, center[2] + dz],
                        self.leaves_id,
                        false,
                    );
                }
            }
        }
    }

    fn paint_roots(
        &mut self,
        trunk_radius: i32,
        min_start_y: i32,
        max_start_y: i32,
        extra_length: i32,
        arched: bool,
    ) {
        let root_count = self.rng.range_i32(3, 4 + trunk_radius);
        let base_angle = self.rng.float01() * TAU;
        for root_index in 0..root_count {
            let angle = base_angle
                + (root_index as f32) * (TAU / (root_count as f32))
                + (self.rng.float01() - 0.5) * 0.45;
            let root_length = (trunk_radius + self.rng.range_i32(2, 4) + extra_length) as f32;
            let root_start_y = self.rng.range_i32(min_start_y, max_start_y) as f32;
            let root_end_y = self.rng.range_i32(-3, -1) as f32;
            let dir_x = angle.cos();
            let dir_z = angle.sin();

            if arched {
                let p0 = [
                    dir_x * (trunk_radius as f32 * 0.5),
                    root_start_y,
                    dir_z * (trunk_radius as f32 * 0.5),
                ];
                let p1 = [
                    dir_x * root_length * 0.65,
                    root_start_y * 0.65 + 0.5,
                    dir_z * root_length * 0.65,
                ];
                let p2 = [dir_x * root_length, root_end_y, dir_z * root_length];
                self.paint_bezier_branch(p0, p1, p2, self.log_id, trunk_radius >= 2, true);
            } else {
                let steps = safe_clamp((root_length * 2.0).ceil(), 1.0, 24.0) as i32;
                let inv_steps = 1.0 / (steps as f32);
                for step in 0..=steps {
                    let t = (step as f32) * inv_steps;
                    let rx = safe_round_i32(dir_x * root_length * t);
                    let rz = safe_round_i32(dir_z * root_length * t);
                    let ry = safe_round_i32(root_start_y * (1.0 - t) * (1.0 - t) + root_end_y * t);
                    self.set([rx, ry, rz], self.log_id, true);
                    if trunk_radius >= 2 && t < 0.6 {
                        self.set([rx, ry - 1, rz], self.log_id, true);
                    }
                }
            }
        }
    }

    fn paint_hanging_vines(&mut self, center: [i32; 3], radius: f32, max_len: i32, chance: f32) {
        if max_len <= 0 || chance <= 0.0 {
            return;
        }
        let radius = safe_clamp(radius, 1.0, 10.0);
        let ir = radius.ceil() as i32;
        let inner_sq = (radius * 0.62) * (radius * 0.62);
        let outer_sq = (radius + 0.35) * (radius + 0.35);
        for dx in -ir..=ir {
            for dz in -ir..=ir {
                let d2 = (dx * dx + dz * dz) as f32;
                if d2 < inner_sq || d2 > outer_sq {
                    continue;
                }
                if self.rng.float01() >= chance {
                    continue;
                }
                let vx = center[0] + dx;
                let vz = center[2] + dz;
                if !self.has([vx, center[1], vz]) {
                    continue;
                }
                let len = self.rng.range_i32(2, max_len);
                for step in 1..=len {
                    let vy = center[1] - step;
                    if vy <= 1 {
                        break;
                    }
                    self.set([vx, vy, vz], self.vine_id, false);
                }
            }
        }
    }
}

struct TreeParams {
    style: i32,
    min_radius: i32,
    max_radius: i32,
    min_height: i32,
    max_height: i32,
    root_chance: f32,
    min_branches: i32,
    max_branches: i32,
    leaf_radius: i32,
    canopy_start_frac: f32,
    sub_branch_chance: f32,
    lean_scale: f32,
    vine_length: i32,
    vine_chance: f32,
    leaf_density: f32,
    tier_spacing: f32,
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
    let v = unsafe { host_param(key.as_ptr(), key.len() as i32, default_value) };
    if v.is_finite() { v } else { default_value }
}

#[no_mangle]
pub extern "C" fn mod_on_generate(
    instance_seed: u32,
    rotation_yaw: u32,
    _anchor_x: i32,
    _anchor_y: i32,
    _anchor_z: i32,
) {
    let log_id = palette_block("log");
    let leaves_id = palette_block("leaves");
    if log_id == 0 || leaves_id == 0 {
        return;
    }

    let vine_id = if param("use_vine_block", 0.0) > 0.5 {
        let v = palette_block("vines");
        if v != 0 { v } else { leaves_id }
    } else {
        leaves_id
    };

    let min_radius = (param("min_trunk_radius", 1.0).round() as i32).clamp(1, 3);
    let max_radius = (param("max_trunk_radius", 3.0).round() as i32).clamp(min_radius, 3);
    let min_height = (param("min_height", 10.0).round() as i32).clamp(4, 30);
    let max_height = (param("max_height", 26.0).round() as i32).clamp(min_height, 30);
    let min_branches = (param("min_branches", 2.0).round() as i32).clamp(1, 12);
    let max_branches = (param("max_branches", 7.0).round() as i32).clamp(min_branches, 12);

    let p = TreeParams {
        style: (param("tree_style", 0.0).round() as i32).clamp(0, 11),
        min_radius,
        max_radius,
        min_height,
        max_height,
        root_chance: param("root_chance", 0.55).clamp(0.0, 1.0),
        min_branches,
        max_branches,
        leaf_radius: (param("leaf_cluster_radius", 3.0).round() as i32).clamp(1, 6),
        canopy_start_frac: param("canopy_start_frac", 0.45).clamp(0.15, 0.85),
        sub_branch_chance: param("sub_branch_chance", 0.35).clamp(0.0, 1.0),
        lean_scale: param("lean_scale", 1.0).clamp(0.0, 3.0),
        vine_length: (param("vine_length", 0.0).round() as i32).clamp(0, 10),
        vine_chance: param("vine_chance", 0.0).clamp(0.0, 1.0),
        leaf_density: param("leaf_density", 1.0).clamp(0.0, 1.0),
        tier_spacing: param("tier_spacing", 2.5).clamp(1.5, 5.0),
    };

    let max_xz = (param("max_offset_xz", 14.0).round() as i32).clamp(4, HARD_MAX_OFFSET_XZ);
    let max_y = (param("max_offset_y", 31.0).round() as i32).clamp(8, HARD_MAX_OFFSET_Y);

    let size_x = (max_xz * 2 + 1) as usize;
    let size_y = (max_y - HARD_MIN_OFFSET_Y + 1) as usize;
    let size_z = (max_xz * 2 + 1) as usize;

    let mut canvas = TreeCanvas {
        grid: vec![0u16; size_x * size_y * size_z],
        occupied: Vec::with_capacity(1024),
        size_x,
        size_z,
        log_id,
        leaves_id,
        vine_id,
        max_xz,
        min_y: HARD_MIN_OFFSET_Y,
        max_y,
        rng: TreeRng::new(instance_seed ^ rotation_yaw.wrapping_mul(0x9E37_79B9)),
    };

    match p.style {
        0 => generate_broadleaf(&mut canvas, &p),
        1 => generate_conifer(&mut canvas, &p),
        2 => generate_swamp_willow(&mut canvas, &p),
        3 => generate_acacia(&mut canvas, &p),
        4 => generate_slender_birch(&mut canvas, &p),
        5 => generate_alpine_windswept(&mut canvas, &p),
        6 => generate_palm(&mut canvas, &p),
        7 => generate_dead_gnarled(&mut canvas, &p),
        8 => generate_giant_mushroom(&mut canvas, &p),
        9 => generate_baobab(&mut canvas, &p),
        10 => generate_mother_oak(&mut canvas, &p),
        11 => generate_poplar(&mut canvas, &p),
        _ => generate_broadleaf(&mut canvas, &p),
    }

    let accent_id = palette_block("accent");
    let accent_chance = if accent_id == 0 {
        0.0
    } else {
        param("accent_chance", 0.0).clamp(0.0, 1.0)
    };
    let mut batch = Vec::with_capacity(canvas.occupied.len());
    for idx in canvas.occupied {
        let idx = idx as usize;
        let mut block_id = canvas.grid[idx];
        if block_id == 0 {
            continue;
        }
        if block_id == leaves_id && accent_chance > 0.0 && canvas.rng.float01() < accent_chance {
            block_id = accent_id;
        }
        let ix = idx % canvas.size_x;
        let rem = idx / canvas.size_x;
        let iz = rem % canvas.size_z;
        let iy = rem / canvas.size_z;
        batch.push(EmittedVoxel {
            x: (ix as i32) - canvas.max_xz,
            y: (iy as i32) + canvas.min_y,
            z: (iz as i32) - canvas.max_xz,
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

fn generate_broadleaf(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_radius = c.rng.range_i32(p.min_radius, p.max_radius);
    let height_span = (p.max_height - p.min_height).max(1);
    let mut tier_low = p.min_height + ((trunk_radius - 1) * height_span) / 3;
    let mut tier_high = (p.min_height + (trunk_radius * height_span) / 3 + 2).min(p.max_height);
    if tier_low > tier_high {
        tier_low = p.min_height;
        tier_high = p.max_height;
    }
    let trunk_height = c.rng.range_i32(tier_low, tier_high);
    let has_roots = c.rng.float01() < p.root_chance;
    let branch_low = (p.min_branches + trunk_radius - 1).min(p.max_branches);
    let branch_count = c.rng.range_i32(branch_low, p.max_branches);

    let mut lean_x = 0.0f32;
    let mut lean_z = 0.0f32;
    if trunk_height >= 10 && c.rng.float01() < 0.65 {
        let angle = c.rng.float01() * TAU;
        let strength = c.rng.float01() * 0.14 * p.lean_scale;
        lean_x = angle.cos() * strength;
        lean_z = angle.sin() * strength;
    }

    for y in -1..=trunk_height {
        let progress = (y.max(0) as f32) / (trunk_height.max(1) as f32);
        let curve = progress * progress * 0.65 + progress * 0.35;
        let cx = safe_round_i32(lean_x * (trunk_height as f32) * curve);
        let cz = safe_round_i32(lean_z * (trunk_height as f32) * curve);
        let r = trunk_radius_at_height(trunk_radius, progress);
        c.paint_disk(cx, y, cz, r, c.log_id, true);
    }

    if has_roots {
        c.paint_roots(trunk_radius, 1, 2, 0, false);
    }

    let base_angle = c.rng.float01() * TAU;
    for i in 0..branch_count {
        let span = (0.88 - p.canopy_start_frac).max(0.15);
        let frac = p.canopy_start_frac
            + span * ((i as f32) / (branch_count.max(1) as f32))
            + c.rng.float01() * 0.10;
        let start_y = safe_clamp(
            ((trunk_height as f32) * frac).round(),
            3.0,
            (trunk_height - 1).max(3) as f32,
        ) as i32;
        let prog = (start_y as f32) / (trunk_height.max(1) as f32);
        let curve = prog * prog * 0.65 + prog * 0.35;
        let sx = lean_x * (trunk_height as f32) * curve;
        let sz = lean_z * (trunk_height as f32) * curve;

        let azimuth = base_angle
            + (i as f32) * TREE_GOLDEN_ANGLE
            + (c.rng.float01() - 0.5) * 0.38;
        let horiz = c.rng.range_i32(3 + trunk_radius / 2, 5 + trunk_radius) as f32;
        let rise = c.rng.range_i32(2, 4 + trunk_radius / 2) as f32;

        let p0 = [sx, start_y as f32, sz];
        let p2 = [
            sx + azimuth.cos() * horiz,
            (start_y as f32) + rise,
            sz + azimuth.sin() * horiz,
        ];
        let p1 = [
            sx + azimuth.cos() * horiz * 0.6,
            (start_y as f32) + rise * 0.35,
            sz + azimuth.sin() * horiz * 0.6,
        ];

        let thick = trunk_radius >= 3 && i < branch_count / 2;
        c.paint_bezier_branch(p0, p1, p2, c.log_id, thick, true);

        let cr = (p.leaf_radius + c.rng.range_i32(-1, 1)).clamp(2, 5) as f32;
        c.paint_ellipsoid_canopy(
            [safe_round_i32(p2[0]), safe_round_i32(p2[1]) + 1, safe_round_i32(p2[2])],
            cr + 0.3,
            (cr * 0.72).max(1.5),
            cr + 0.3,
            0.35,
            0.35,
        );

        if c.rng.float01() < p.sub_branch_chance && horiz >= 4.0 {
            let sub_az = azimuth + if c.rng.float01() < 0.5 { 0.85 } else { -0.85 };
            let sub_len = c.rng.range_f32(2.5, 4.0);
            let sub_start = [
                (p0[0] + p2[0]) * 0.5,
                (p0[1] + p2[1]) * 0.5,
                (p0[2] + p2[2]) * 0.5,
            ];
            let sub_end = [
                sub_start[0] + sub_az.cos() * sub_len,
                sub_start[1] + c.rng.range_f32(1.5, 3.0),
                sub_start[2] + sub_az.sin() * sub_len,
            ];
            let sub_ctrl = [
                (sub_start[0] + sub_end[0]) * 0.5,
                sub_start[1] + 0.5,
                (sub_start[2] + sub_end[2]) * 0.5,
            ];
            c.paint_bezier_branch(sub_start, sub_ctrl, sub_end, c.log_id, false, true);
            c.paint_ellipsoid_canopy(
                [
                    safe_round_i32(sub_end[0]),
                    safe_round_i32(sub_end[1]) + 1,
                    safe_round_i32(sub_end[2]),
                ],
                (cr - 0.6).max(1.8),
                1.6,
                (cr - 0.6).max(1.8),
                0.38,
                0.35,
            );
        }
    }

    let top_x = safe_round_i32(lean_x * (trunk_height as f32));
    let top_z = safe_round_i32(lean_z * (trunk_height as f32));
    let crown_r = (p.leaf_radius + trunk_radius / 2).clamp(2, 6) as f32;
    c.paint_ellipsoid_canopy(
        [top_x, trunk_height + 1, top_z],
        crown_r + 0.4,
        (crown_r * 0.78).max(2.0),
        crown_r + 0.4,
        0.32,
        0.35,
    );
}

fn generate_conifer(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_radius = c.rng.range_i32(p.min_radius, p.max_radius);
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);

    let lean_angle = c.rng.float01() * TAU;
    let lean_strength = c.rng.float01() * 0.03 * p.lean_scale;
    let lean_x = lean_angle.cos() * lean_strength;
    let lean_z = lean_angle.sin() * lean_strength;

    for y in -1..=trunk_height {
        let prog = (y.max(0) as f32) / (trunk_height.max(1) as f32);
        let cx = safe_round_i32(lean_x * (y.max(0) as f32));
        let cz = safe_round_i32(lean_z * (y.max(0) as f32));
        let r = if trunk_radius >= 2 && prog < 0.35 { 2 } else { 1 };
        c.paint_disk(cx, y, cz, r, c.log_id, true);
    }

    if c.rng.float01() < p.root_chance {
        c.paint_roots(trunk_radius, 1, 1, 0, false);
    }

    let start_y = safe_clamp(
        ((trunk_height as f32) * p.canopy_start_frac).round(),
        2.0,
        (trunk_height - 4).max(2) as f32,
    ) as i32;
    let foliage_top = trunk_height + 2;
    let foliage_span = (foliage_top - start_y).max(1) as f32;
    let max_cone_r = (p.leaf_radius as f32) + (trunk_radius as f32 - 1.0) * 0.8 + 0.6;
    let tier_step = p.tier_spacing;

    for y in start_y..=foliage_top {
        let prog = ((y - start_y) as f32) / foliage_span;
        let cx = safe_round_i32(lean_x * (y.min(trunk_height) as f32));
        let cz = safe_round_i32(lean_z * (y.min(trunk_height) as f32));

        if y == foliage_top {
            c.set([cx, y, cz], c.leaves_id, false);
            continue;
        }
        if y == foliage_top - 1 {
            c.set([cx, y, cz], c.leaves_id, false);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if c.rng.float01() < 0.75 {
                    c.set([cx + dx, y, cz + dz], c.leaves_id, false);
                }
            }
            continue;
        }

        let tier_phase = ((y - start_y) as f32) % tier_step;
        let norm_phase = tier_phase / tier_step;
        let whorl_mult = 1.08 - norm_phase * 0.42;

        let cone_env = max_cone_r * (1.0 - prog).max(0.0).powf(0.88);
        let layer_r = safe_clamp(cone_env * whorl_mult, 0.8, 8.0);
        let ir = layer_r.ceil() as i32;
        let r_sq = (layer_r + 0.25) * (layer_r + 0.25);

        if tier_phase < 0.9 && layer_r >= 3.2 {
            let boughs = 4 + (c.rng.next_u32() % 2) as i32;
            let b_offset = c.rng.float01() * TAU;
            for b in 0..boughs {
                let az = b_offset + (b as f32) * (TAU / (boughs as f32));
                let blen = layer_r * 0.62;
                let p0 = [cx as f32, (y + 1) as f32, cz as f32];
                let p1 = [
                    cx as f32 + az.cos() * blen * 0.5,
                    (y + 1) as f32,
                    cz as f32 + az.sin() * blen * 0.5,
                ];
                let p2 = [
                    cx as f32 + az.cos() * blen,
                    y as f32,
                    cz as f32 + az.sin() * blen,
                ];
                c.paint_bezier_branch(p0, p1, p2, c.log_id, false, true);
            }
        }

        for dx in -ir..=ir {
            for dz in -ir..=ir {
                let d2 = (dx * dx + dz * dz) as f32;
                if d2 > r_sq {
                    continue;
                }
                if d2 > r_sq * 0.62 {
                    let angle_mod = ((dx as f32).atan2(dz as f32) * 5.0 + (y as f32) * 0.7).sin();
                    if angle_mod < -0.15 && c.rng.float01() < 0.55 {
                        continue;
                    }
                }
                c.set([cx + dx, y, cz + dz], c.leaves_id, false);
                if tier_phase < 0.8 && d2 > r_sq * 0.72 && y > start_y && c.rng.float01() < 0.30 {
                    c.set([cx + dx, y - 1, cz + dz], c.leaves_id, false);
                }
            }
        }
    }
}

fn generate_swamp_willow(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_radius = c.rng.range_i32(p.min_radius, p.max_radius);
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);
    let branch_count = c.rng.range_i32(p.min_branches, p.max_branches);

    let lean_angle = c.rng.float01() * TAU;
    let lean_mag = c.rng.range_f32(0.08, 0.22) * p.lean_scale;
    let lean_x = lean_angle.cos() * lean_mag;
    let lean_z = lean_angle.sin() * lean_mag;

    let arched_roots = p.root_chance >= 0.85;
    let trunk_start_y = if arched_roots { 1 } else { -1 };

    for y in trunk_start_y..=trunk_height {
        let prog = (y.max(0) as f32) / (trunk_height.max(1) as f32);
        let sway = (prog * PI).sin() * 0.6;
        let cx = safe_round_i32(lean_x * (y as f32) + lean_angle.sin() * sway);
        let cz = safe_round_i32(lean_z * (y as f32) - lean_angle.cos() * sway);
        let r = trunk_radius_at_height(trunk_radius, prog);
        c.paint_disk(cx, y, cz, r, c.log_id, true);
    }

    if c.rng.float01() < p.root_chance {
        if arched_roots {
            c.paint_roots(trunk_radius, 2, 4, 2, true);
        } else {
            c.paint_roots(trunk_radius, 1, 3, 1, false);
        }
    }

    let base_angle = c.rng.float01() * TAU;
    let mut canopy_centers: Vec<([i32; 3], f32)> = Vec::new();

    for i in 0..branch_count {
        let frac = p.canopy_start_frac
            + (0.92 - p.canopy_start_frac).max(0.15) * ((i as f32) / (branch_count.max(1) as f32));
        let start_y = safe_clamp(((trunk_height as f32) * frac).round(), 4.0, trunk_height as f32) as i32;
        let sx = lean_x * (start_y as f32);
        let sz = lean_z * (start_y as f32);

        let az = base_angle + (i as f32) * TREE_GOLDEN_ANGLE + c.rng.range_f32(-0.3, 0.3);
        let horiz = c.rng.range_f32(4.0, 6.5 + trunk_radius as f32);
        let arch_peak = c.rng.range_f32(2.5, 4.2);
        let tip_drop = c.rng.range_f32(-0.5, 1.5);

        let p0 = [sx, start_y as f32, sz];
        let p1 = [
            sx + az.cos() * horiz * 0.55,
            (start_y as f32) + arch_peak,
            sz + az.sin() * horiz * 0.55,
        ];
        let p2 = [
            sx + az.cos() * horiz,
            (start_y as f32) + tip_drop,
            sz + az.sin() * horiz,
        ];
        c.paint_bezier_branch(p0, p1, p2, c.log_id, trunk_radius >= 2, true);

        let cr = (p.leaf_radius as f32) + c.rng.range_f32(-0.3, 0.9);
        let center = [safe_round_i32(p2[0]), safe_round_i32(p2[1]) + 1, safe_round_i32(p2[2])];
        c.paint_ellipsoid_canopy(center, cr + 0.6, 1.8, cr + 0.6, 0.30, 0.0);
        canopy_centers.push((center, cr + 0.6));
    }

    let top_x = safe_round_i32(lean_x * (trunk_height as f32));
    let top_z = safe_round_i32(lean_z * (trunk_height as f32));
    let crown_r = (p.leaf_radius as f32) + 1.2;
    let crown_center = [top_x, trunk_height + 1, top_z];
    c.paint_ellipsoid_canopy(crown_center, crown_r, 2.2, crown_r, 0.28, 0.0);
    canopy_centers.push((crown_center, crown_r));

    for (center, r) in canopy_centers {
        c.paint_hanging_vines(center, r, p.vine_length, p.vine_chance);
    }
}

fn generate_acacia(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_radius = c.rng.range_i32(p.min_radius, p.max_radius).min(2);
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);
    let arm_count = c.rng.range_i32(p.min_branches, p.max_branches).clamp(2, 5);

    let fork_y = safe_round_i32((trunk_height as f32) * c.rng.range_f32(0.42, 0.58)).max(3);
    let lean_az = c.rng.float01() * TAU;
    let lean_dist = c.rng.range_f32(1.5, 3.2) * p.lean_scale;
    let fork_x = lean_az.cos() * lean_dist;
    let fork_z = lean_az.sin() * lean_dist;

    for y in -1..=fork_y {
        let t = (y.max(0) as f32) / (fork_y.max(1) as f32);
        let cx = safe_round_i32(fork_x * t);
        let cz = safe_round_i32(fork_z * t);
        let r = if trunk_radius >= 2 && t < 0.45 { 2 } else { 1 };
        c.paint_disk(cx, y, cz, r, c.log_id, true);
    }

    if c.rng.float01() < p.root_chance {
        c.paint_roots(trunk_radius, 1, 1, 0, false);
    }

    let base_az = c.rng.float01() * TAU;
    for i in 0..arm_count {
        let az = base_az
            + (i as f32) * (TAU / (arm_count as f32))
            + c.rng.range_f32(-0.35, 0.35);
        let reach = c.rng.range_f32(4.0, 7.5);
        let end_y = (trunk_height + c.rng.range_i32(-2, 1)).max(fork_y + 3) as f32;

        let p0 = [fork_x, fork_y as f32, fork_z];
        let p1 = [
            fork_x + az.cos() * reach * 0.45,
            (fork_y as f32) + (end_y - fork_y as f32) * 0.75,
            fork_z + az.sin() * reach * 0.45,
        ];
        let p2 = [fork_x + az.cos() * reach, end_y, fork_z + az.sin() * reach];
        c.paint_bezier_branch(p0, p1, p2, c.log_id, false, true);

        let r_base = (p.leaf_radius as f32) + c.rng.range_f32(0.4, 1.4);
        let cx = safe_round_i32(p2[0]);
        let cy = safe_round_i32(p2[1]);
        let cz = safe_round_i32(p2[2]);

        paint_flat_disc(c, [cx, cy, cz], r_base, 0.32);
        paint_flat_disc(c, [cx, cy + 1, cz], (r_base - 1.35).max(1.4), 0.38);
    }
}

fn paint_flat_disc(c: &mut TreeCanvas, center: [i32; 3], radius: f32, edge_sparsity: f32) {
    let radius = safe_clamp(radius, 1.0, 8.0);
    let ir = radius.ceil() as i32;
    let r_sq = (radius + 0.2) * (radius + 0.2);
    for dx in -ir..=ir {
        for dz in -ir..=ir {
            let d2 = (dx * dx + dz * dz) as f32;
            if d2 > r_sq {
                continue;
            }
            if d2 > r_sq * 0.65 && c.rng.float01() < edge_sparsity {
                continue;
            }
            c.set([center[0] + dx, center[1], center[2] + dz], c.leaves_id, false);
        }
    }
}

fn generate_slender_birch(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);
    let lean_az = c.rng.float01() * TAU;
    let lean_mag = c.rng.range_f32(0.0, 0.06) * p.lean_scale;
    let lean_x = lean_az.cos() * lean_mag;
    let lean_z = lean_az.sin() * lean_mag;

    for y in -1..=trunk_height {
        let cx = safe_round_i32(lean_x * (y.max(0) as f32));
        let cz = safe_round_i32(lean_z * (y.max(0) as f32));
        c.set([cx, y, cz], c.log_id, true);
    }

    let twig_count = c.rng.range_i32(p.min_branches, p.max_branches);
    let base_az = c.rng.float01() * TAU;
    for i in 0..twig_count {
        let frac = p.canopy_start_frac
            + (0.82 - p.canopy_start_frac).max(0.1) * ((i as f32) / (twig_count.max(1) as f32));
        let sy = safe_round_i32((trunk_height as f32) * frac);
        let sx = lean_x * (sy as f32);
        let sz = lean_z * (sy as f32);
        let az = base_az + (i as f32) * TREE_GOLDEN_ANGLE;
        let len = c.rng.range_f32(1.5, 2.8);
        let p0 = [sx, sy as f32, sz];
        let p1 = [
            sx + az.cos() * len * 0.5,
            sy as f32 + 1.0,
            sz + az.sin() * len * 0.5,
        ];
        let p2 = [sx + az.cos() * len, sy as f32 + 2.2, sz + az.sin() * len];
        c.paint_bezier_branch(p0, p1, p2, c.log_id, false, true);
    }

    let canopy_bottom = safe_round_i32((trunk_height as f32) * p.canopy_start_frac);
    let canopy_top = trunk_height + 2;
    let mid_y = (canopy_bottom + canopy_top) / 2;
    let half_h = ((canopy_top - canopy_bottom) as f32 * 0.5).max(2.5);
    let base_r = (p.leaf_radius as f32).clamp(2.0, 3.8);

    let mid_x = safe_round_i32(lean_x * (mid_y as f32));
    let mid_z = safe_round_i32(lean_z * (mid_y as f32));
    c.paint_ellipsoid_canopy([mid_x, mid_y, mid_z], base_r, half_h, base_r, 0.42, 1.0);

    for puff in 0..3 {
        let py = canopy_bottom + ((canopy_top - canopy_bottom) * (puff + 1)) / 4;
        let az = base_az + (puff as f32) * 2.1;
        let px = safe_round_i32(lean_x * (py as f32) + az.cos() * 1.1);
        let pz = safe_round_i32(lean_z * (py as f32) + az.sin() * 1.1);
        let pr = if puff == 2 { base_r * 0.72 } else { base_r * 0.88 };
        c.paint_ellipsoid_canopy([px, py, pz], pr, 2.2, pr, 0.44, 1.0);
    }
}

fn generate_alpine_windswept(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_radius = c.rng.range_i32(p.min_radius, p.max_radius).min(2);
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);
    let wind_az = c.rng.float01() * TAU;
    let wx = wind_az.cos();
    let wz = wind_az.sin();
    let bend_total = c.rng.range_f32(3.0, 6.0) * p.lean_scale;

    for y in -1..=trunk_height {
        let prog = (y.max(0) as f32) / (trunk_height.max(1) as f32);
        let shift = bend_total * prog * prog;
        let cx = safe_round_i32(wx * shift);
        let cz = safe_round_i32(wz * shift);
        let r = if trunk_radius >= 2 && prog < 0.4 { 2 } else { 1 };
        c.paint_disk(cx, y, cz, r, c.log_id, true);
    }

    if c.rng.float01() < p.root_chance {
        c.paint_roots(trunk_radius, 1, 2, 1, false);
    }

    let branch_count = c.rng.range_i32(p.min_branches, p.max_branches);
    for i in 0..branch_count {
        let frac = p.canopy_start_frac
            + (0.94 - p.canopy_start_frac).max(0.15) * ((i as f32) / (branch_count.max(1) as f32));
        let sy = safe_clamp(((trunk_height as f32) * frac).round(), 3.0, trunk_height as f32) as i32;
        let prog = (sy as f32) / (trunk_height.max(1) as f32);
        let sx = wx * bend_total * prog * prog;
        let sz = wz * bend_total * prog * prog;

        let downwind = c.rng.float01() < 0.82;
        let az = if downwind {
            wind_az + c.rng.range_f32(-0.85, 0.85)
        } else {
            wind_az + PI + c.rng.range_f32(-0.5, 0.5)
        };
        let len = if downwind {
            c.rng.range_f32(3.0, 5.5) * (1.15 - prog * 0.35)
        } else {
            c.rng.range_f32(1.5, 2.5)
        };

        let p0 = [sx, sy as f32, sz];
        let p1 = [
            sx + az.cos() * len * 0.5,
            sy as f32 + 0.8,
            sz + az.sin() * len * 0.5,
        ];
        let p2 = [
            sx + az.cos() * len,
            sy as f32 + c.rng.range_f32(0.0, 1.5),
            sz + az.sin() * len,
        ];
        c.paint_bezier_branch(p0, p1, p2, c.log_id, false, true);

        if downwind && c.rng.float01() < p.leaf_density {
            let r = ((p.leaf_radius as f32) * (1.05 - prog * 0.3)).max(1.6);
            let cx = safe_round_i32(p2[0] + wx * 0.8);
            let cy = safe_round_i32(p2[1]);
            let cz = safe_round_i32(p2[2] + wz * 0.8);
            c.paint_ellipsoid_canopy([cx, cy, cz], r, 1.15, r, 0.35, 0.0);
        }
    }

    let top_x = safe_round_i32(wx * (bend_total + 1.0));
    let top_z = safe_round_i32(wz * (bend_total + 1.0));
    c.paint_ellipsoid_canopy(
        [top_x, trunk_height + 1, top_z],
        (p.leaf_radius as f32).max(2.0),
        1.25,
        (p.leaf_radius as f32).max(2.0),
        0.34,
        0.0,
    );
}

fn generate_palm(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);
    let lean_az = c.rng.float01() * TAU;
    let lean_dist = c.rng.range_f32(2.2, 4.8) * p.lean_scale;
    let lx = lean_az.cos() * lean_dist;
    let lz = lean_az.sin() * lean_dist;

    c.paint_disk(0, -1, 0, 2, c.log_id, true);
    c.paint_disk(0, 0, 0, 2, c.log_id, true);

    let p0 = [0.0, 0.0, 0.0];
    let p1 = [lx * 0.28, (trunk_height as f32) * 0.55, lz * 0.28];
    let p2 = [lx, trunk_height as f32, lz];
    c.paint_bezier_branch(p0, p1, p2, c.log_id, false, true);

    let crown_x = safe_round_i32(lx);
    let crown_y = trunk_height;
    let crown_z = safe_round_i32(lz);

    c.paint_disk(crown_x, crown_y + 1, crown_z, 2, c.leaves_id, false);
    c.set([crown_x, crown_y + 2, crown_z], c.leaves_id, false);

    let frond_count = c.rng.range_i32(p.min_branches, p.max_branches).clamp(5, 9);
    let base_az = c.rng.float01() * TAU;
    for i in 0..frond_count {
        let az = base_az
            + (i as f32) * (TAU / (frond_count as f32))
            + c.rng.range_f32(-0.18, 0.18);
        let dx = az.cos();
        let dz = az.sin();
        let px = -dz;
        let pz = dx;
        let frond_len = (p.leaf_radius as f32) + c.rng.range_f32(1.5, 3.2);
        let drop = c.rng.range_f32(1.2, 2.8);

        let f0 = [crown_x as f32, (crown_y + 1) as f32, crown_z as f32];
        let f1 = [
            crown_x as f32 + dx * frond_len * 0.55,
            (crown_y as f32) + 2.6,
            crown_z as f32 + dz * frond_len * 0.55,
        ];
        let f2 = [
            crown_x as f32 + dx * frond_len,
            (crown_y as f32) - drop,
            crown_z as f32 + dz * frond_len,
        ];

        let steps = safe_clamp((frond_len * 2.0).ceil(), 4.0, 28.0) as i32;
        let inv_steps = 1.0 / (steps as f32);
        for step in 1..=steps {
            let t = (step as f32) * inv_steps;
            let omt = 1.0 - t;
            let w0 = omt * omt;
            let w1 = 2.0 * omt * t;
            let w2 = t * t;
            let fx = w0 * f0[0] + w1 * f1[0] + w2 * f2[0];
            let fy = w0 * f0[1] + w1 * f1[1] + w2 * f2[1];
            let fz = w0 * f0[2] + w1 * f1[2] + w2 * f2[2];
            let ix = safe_round_i32(fx);
            let iy = safe_round_i32(fy);
            let iz = safe_round_i32(fz);
            c.set([ix, iy, iz], c.leaves_id, false);

            if t > 0.22 && t < 0.72 {
                c.set([safe_round_i32(fx + px * 0.85), iy, safe_round_i32(fz + pz * 0.85)], c.leaves_id, false);
                c.set([safe_round_i32(fx - px * 0.85), iy, safe_round_i32(fz - pz * 0.85)], c.leaves_id, false);
            }
        }
    }
}

fn generate_dead_gnarled(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_radius = c.rng.range_i32(p.min_radius, p.max_radius).min(2);
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);

    let mid_y = (trunk_height as f32) * 0.5;
    let mid_az = c.rng.float01() * TAU;
    let mid_shift = c.rng.range_f32(1.0, 2.6) * p.lean_scale;
    let top_az = mid_az + c.rng.range_f32(-1.3, 1.3);
    let top_shift = c.rng.range_f32(1.5, 3.8) * p.lean_scale;

    let p0 = [0.0, -1.0, 0.0];
    let p1 = [mid_az.cos() * mid_shift, mid_y, mid_az.sin() * mid_shift];
    let p2 = [
        top_az.cos() * top_shift,
        trunk_height as f32,
        top_az.sin() * top_shift,
    ];
    c.paint_bezier_branch(p0, p1, p2, c.log_id, trunk_radius >= 2, true);
    if trunk_radius >= 2 {
        c.paint_disk(0, -1, 0, 2, c.log_id, true);
        c.paint_disk(0, 0, 0, 2, c.log_id, true);
    }

    if c.rng.float01() < p.root_chance {
        c.paint_roots(trunk_radius, 1, 2, 0, false);
    }

    let branch_count = c.rng.range_i32(p.min_branches, p.max_branches);
    let base_az = c.rng.float01() * TAU;
    for i in 0..branch_count {
        let t = p.canopy_start_frac
            + (0.95 - p.canopy_start_frac).max(0.15) * ((i as f32) / (branch_count.max(1) as f32));
        let omt = 1.0 - t;
        let sx = omt * omt * p0[0] + 2.0 * omt * t * p1[0] + t * t * p2[0];
        let sy = omt * omt * p0[1] + 2.0 * omt * t * p1[1] + t * t * p2[1];
        let sz = omt * omt * p0[2] + 2.0 * omt * t * p1[2] + t * t * p2[2];

        let az = base_az + (i as f32) * TREE_GOLDEN_ANGLE + c.rng.range_f32(-0.4, 0.4);
        let len = c.rng.range_f32(2.5, 5.2);
        let rise = c.rng.range_f32(1.5, 3.8);

        let b0 = [sx, sy, sz];
        let b1 = [
            sx + az.cos() * len * 0.55 + c.rng.range_f32(-0.8, 0.8),
            sy + rise * 0.35,
            sz + az.sin() * len * 0.55 + c.rng.range_f32(-0.8, 0.8),
        ];
        let b2 = [sx + az.cos() * len, sy + rise, sz + az.sin() * len];
        c.paint_bezier_branch(b0, b1, b2, c.log_id, false, true);

        if c.rng.float01() < p.sub_branch_chance {
            let faz = az + if c.rng.float01() < 0.5 { 0.9 } else { -0.9 };
            let flen = c.rng.range_f32(1.6, 2.8);
            let f2 = [
                b1[0] + faz.cos() * flen,
                b1[1] + c.rng.range_f32(1.0, 2.2),
                b1[2] + faz.sin() * flen,
            ];
            c.paint_bezier_branch(b1, b1, f2, c.log_id, false, true);
        }

        if p.leaf_density > 0.01 && c.rng.float01() < p.leaf_density {
            let r = (p.leaf_radius as f32).clamp(1.2, 2.4);
            c.paint_ellipsoid_canopy(
                [safe_round_i32(b2[0]), safe_round_i32(b2[1]) + 1, safe_round_i32(b2[2])],
                r,
                1.2,
                r,
                0.55,
                0.5,
            );
        }
    }
}

fn generate_giant_mushroom(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_radius = c.rng.range_i32(p.min_radius, p.max_radius);
    let stem_height = c.rng.range_i32(p.min_height, p.max_height);
    let lean_angle = c.rng.float01() * TAU;
    let lean_reach = c.rng.range_f32(0.0, 1.6) * p.lean_scale;
    for y in -1..=stem_height {
        let progress = (y.max(0) as f32) / (stem_height as f32);
        let bend = (progress * PI).sin() * lean_reach;
        let radius = if y <= 1 { trunk_radius + 1 } else { trunk_radius };
        c.paint_disk(
            safe_round_i32(lean_angle.cos() * bend),
            y,
            safe_round_i32(lean_angle.sin() * bend),
            radius.min(3),
            c.log_id,
            true,
        );
    }
    let cap_radius = p.leaf_radius as f32 + c.rng.range_f32(0.2, 1.4);
    let cap_height = (cap_radius * p.canopy_start_frac * 1.6).max(2.0);
    let layers = safe_round_i32(cap_height);
    for layer in 0..=layers {
        let height_fraction = (layer as f32) / cap_height;
        let radius = cap_radius * (1.0 - height_fraction * height_fraction).max(0.08).sqrt();
        paint_cap_ring(c, stem_height + layer - 1, radius, if layer == layers { 0.0 } else { radius - 1.7 });
    }
    paint_cap_ring(c, stem_height - 2, cap_radius, cap_radius - 1.1);
}

fn paint_cap_ring(c: &mut TreeCanvas, y: i32, outer: f32, inner: f32) {
    let reach = outer.ceil() as i32;
    for dx in -reach..=reach {
        for dz in -reach..=reach {
            let distance = ((dx * dx + dz * dz) as f32).sqrt();
            if distance <= outer + 0.25 && distance >= inner {
                c.set([dx, y, dz], c.leaves_id, false);
            }
        }
    }
}

fn generate_baobab(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);
    for y in -2..=trunk_height {
        let progress = (y.max(0) as f32) / (trunk_height as f32);
        let bulge = 1.0 + (progress * PI).sin() * 0.35 - progress * 0.25;
        let radius = 2.6 * bulge;
        let reach = radius.ceil() as i32;
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                if ((dx * dx + dz * dz) as f32) <= radius * radius + 0.6 {
                    c.set([dx, y, dz], c.log_id, true);
                }
            }
        }
    }
    let branch_count = c.rng.range_i32(p.min_branches, p.max_branches);
    let base_angle = c.rng.float01() * TAU;
    for branch in 0..branch_count {
        let angle = base_angle + (branch as f32) * (TAU / (branch_count as f32)) + c.rng.range_f32(-0.25, 0.25);
        let reach = c.rng.range_f32(5.0, 8.5);
        let rise = c.rng.range_f32(3.0, 5.5);
        let start = [angle.cos() * 1.5, (trunk_height - 1) as f32, angle.sin() * 1.5];
        let end = [angle.cos() * reach, trunk_height as f32 + rise, angle.sin() * reach];
        let middle = [end[0] * 0.75, trunk_height as f32 + rise * 0.3, end[2] * 0.75];
        c.paint_bezier_branch(start, middle, end, c.log_id, true, true);
        let center = [safe_round_i32(end[0]), safe_round_i32(end[1]) + 1, safe_round_i32(end[2])];
        let radius = p.leaf_radius as f32 + c.rng.range_f32(-0.4, 0.8);
        c.paint_ellipsoid_canopy(center, radius, 1.6, radius, 0.4, 0.0);
    }
}

fn generate_mother_oak(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);
    for y in -2..=trunk_height {
        let progress = (y.max(0) as f32) / (trunk_height as f32);
        let radius = 3.6 - progress * 1.8 + if y < 3 { (3 - y) as f32 * 0.35 } else { 0.0 };
        let reach = radius.ceil() as i32;
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                if ((dx * dx + dz * dz) as f32) <= radius * radius {
                    c.set([dx, y, dz], c.log_id, true);
                }
            }
        }
    }
    c.paint_roots(3, 1, 4, 5, false);
    let branch_count = c.rng.range_i32(p.min_branches, p.max_branches);
    let base_angle = c.rng.float01() * TAU;
    let mut canopy_centers = Vec::with_capacity(branch_count as usize);
    for branch in 0..branch_count {
        let progress = p.canopy_start_frac + (0.95 - p.canopy_start_frac) * (branch as f32) / (branch_count as f32);
        let start_y = trunk_height as f32 * progress;
        let angle = base_angle + (branch as f32) * TREE_GOLDEN_ANGLE;
        let reach = (10.5 - progress * 4.5) * c.rng.range_f32(0.85, 1.05);
        let end = [angle.cos() * reach, start_y + c.rng.range_f32(2.0, 4.5), angle.sin() * reach];
        let middle = [end[0] * 0.5, start_y + 0.6, end[2] * 0.5];
        c.paint_bezier_branch([0.0, start_y, 0.0], middle, end, c.log_id, true, true);
        let center = end.map(safe_round_i32);
        let radius = p.leaf_radius as f32 + c.rng.range_f32(-0.6, 0.4);
        c.paint_ellipsoid_canopy(center, radius, radius * 0.6, radius, 0.3, 0.4);
        canopy_centers.push((center, radius));
    }
    let crown = p.leaf_radius as f32 + 1.0;
    c.paint_ellipsoid_canopy([0, trunk_height + 1, 0], crown, crown * 0.6, crown, 0.28, 0.4);
    for (center, radius) in canopy_centers {
        c.paint_hanging_vines(center, radius, p.vine_length, p.vine_chance);
    }
}

fn generate_poplar(c: &mut TreeCanvas, p: &TreeParams) {
    let trunk_height = c.rng.range_i32(p.min_height, p.max_height);
    for y in -1..=trunk_height {
        c.set([0, y, 0], c.log_id, true);
    }
    let canopy_bottom = ((trunk_height as f32) * p.canopy_start_frac) as i32;
    let canopy_top = trunk_height + 3;
    for y in canopy_bottom..=canopy_top {
        let progress = ((y - canopy_bottom) as f32) / ((canopy_top - canopy_bottom).max(1) as f32);
        let radius = p.leaf_radius as f32 * (progress * PI * 0.92 + 0.22).sin().max(0.2);
        paint_flat_disc(c, [0, y, 0], radius, 0.3);
    }
}

fn trunk_radius_at_height(base_radius: i32, progress: f32) -> i32 {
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

fn is_finite3(v: [f32; 3]) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

fn chebyshev3(a: [f32; 3], b: [f32; 3]) -> f32 {
    (b[0] - a[0])
        .abs()
        .max((b[1] - a[1]).abs())
        .max((b[2] - a[2]).abs())
}

fn safe_clamp(v: f32, low: f32, high: f32) -> f32 {
    if v.is_finite() {
        v.clamp(low, high)
    } else {
        low
    }
}

fn safe_round_i32(v: f32) -> i32 {
    safe_clamp(v, -64.0, 64.0).round() as i32
}