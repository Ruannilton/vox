use std::sync::Arc;

use vox_vpack::caves::{CompiledCaveConfig, evaluate_cave_carve_cpu};
use vox_vpack::CompiledNoiseGraphs;

use crate::model::ModProject;
use crate::ore_model::OreAsset;

pub(crate) const ORE_PREVIEW_WIDTH: usize = 256;
pub(crate) const ORE_PREVIEW_HEIGHT: usize = 160;
const PREVIEW_MIN_Y: i32 = 0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OrePreviewStats {
    pub(crate) placed_voxels: usize,
    pub(crate) rejected_altitude: usize,
    pub(crate) rejected_air: usize,
    pub(crate) cave_cells: usize,
    pub(crate) solid_cells: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OrePreviewCell {
    pub(crate) world_x: i32,
    pub(crate) world_y: i32,
    pub(crate) world_z: i32,
    pub(crate) label: String,
}

pub(crate) struct OrePreviewMap {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) rgba: Vec<u8>,
    pub(crate) stats: OrePreviewStats,
    pub(crate) origin_x: i32,
    pub(crate) slice_z: i32,
    pub(crate) labels: Vec<String>,
}

impl OrePreviewMap {
    pub(crate) fn cell_at(&self, px_x: usize, px_y: usize) -> Option<OrePreviewCell> {
        if px_x >= self.width || px_y >= self.height {
            return None;
        }
        let world_x = self.origin_x + px_x as i32;
        let world_y = PREVIEW_MIN_Y + (self.height - 1 - px_y) as i32;
        let label = self
            .labels
            .get(px_y * self.width + px_x)
            .cloned()
            .unwrap_or_default();
        Some(OrePreviewCell {
            world_x,
            world_y,
            world_z: self.slice_z,
            label,
        })
    }
}

pub(crate) fn generate_ore_preview(
    project: &ModProject,
    selected_ore: Option<&OreAsset>,
    seed: u32,
    origin_x: i32,
    slice_z: i32,
) -> Arc<OrePreviewMap> {
    let graphs = CompiledNoiseGraphs::default();
    let caves = project
        .manifest
        .worldgen
        .as_ref()
        .and_then(|wg| wg.caves.as_ref())
        .and_then(|doc| CompiledCaveConfig::compile(doc, &graphs).ok())
        .unwrap_or_else(|| {
            CompiledCaveConfig::from_json_or_default("", &graphs).expect("default caves")
        });

    let width = ORE_PREVIEW_WIDTH;
    let height = ORE_PREVIEW_HEIGHT;
    let mut rgba = vec![0u8; width * height * 4];
    let mut labels = vec![String::new(); width * height];
    let mut stats = OrePreviewStats {
        placed_voxels: 0,
        rejected_altitude: 0,
        rejected_air: 0,
        cave_cells: 0,
        solid_cells: 0,
    };

    let selected_min_y = selected_ore
        .and_then(|ore| ore.range("altitude")[0])
        .unwrap_or(0.0) as i32;
    let selected_max_y = selected_ore
        .and_then(|ore| ore.range("altitude")[1])
        .unwrap_or(160.0) as i32;
    let selected_chance = selected_ore
        .and_then(|ore| ore.number("chance"))
        .unwrap_or(1.0) as f32;
    let selected_veins = selected_ore
        .and_then(|ore| ore.number("veins_per_chunk"))
        .unwrap_or(8.0) as f32;
    let selected_density = (selected_veins / 64.0 * selected_chance).clamp(0.0, 0.85);
    let selected_avoid_air = selected_ore.is_some_and(|ore| ore.air_exposure() == "avoid");
    let selected_require_air = selected_ore.is_some_and(|ore| ore.air_exposure() == "require");
    let selected_peak = selected_ore
        .filter(|ore| ore.distribution_kind() == "triangular")
        .and_then(|ore| ore.distribution_peak());

    let surface_height_at = |world_x: i32| -> i32 {
        let wave = ((world_x as f32 * 0.025).sin() * 14.0
            + (world_x as f32 * 0.008 + slice_z as f32 * 0.01).cos() * 18.0)
            as i32;
        (118 + wave).clamp(80, 154)
    };

    let mut solid_grid = vec![false; width * height];
    let mut column_heights = vec![0i32; width];
    for px_x in 0..width {
        let world_x = origin_x + px_x as i32;
        let col_height = surface_height_at(world_x);
        column_heights[px_x] = col_height;
        for px_y in 0..height {
            let world_y = PREVIEW_MIN_Y + (height - 1 - px_y) as i32;
            let idx = px_y * width + px_x;
            if world_y > col_height {
                solid_grid[idx] = false;
            } else {
                let carved = evaluate_cave_carve_cpu(
                    &caves,
                    &graphs,
                    seed,
                    col_height,
                    true,
                    [world_x, world_y, slice_z],
                    1.0,
                );
                solid_grid[idx] = !carved;
            }
        }
    }

    for px_y in 0..height {
        let world_y = PREVIEW_MIN_Y + (height - 1 - px_y) as i32;
        for px_x in 0..width {
            let world_x = origin_x + px_x as i32;
            let col_height = column_heights[px_x];
            let idx = px_y * width + px_x;
            let base_color: [u8; 4];
            if world_y > col_height {
                base_color = [23, 25, 29, 255];
                labels[idx] = "Ar".to_string();
            } else if !solid_grid[idx] {
                stats.cave_cells += 1;
                base_color = [14, 16, 20, 255];
                labels[idx] = "Caverna".to_string();
            } else {
                stats.solid_cells += 1;
                let depth = col_height - world_y;
                if depth == 0 {
                    base_color = [88, 128, 72, 255];
                    labels[idx] = "Superfície".to_string();
                } else if depth <= 4 {
                    base_color = [110, 84, 62, 255];
                    labels[idx] = "Subsolo".to_string();
                } else if world_y < 36 {
                    base_color = [56, 62, 72, 255];
                    labels[idx] = "Rocha profunda".to_string();
                } else {
                    base_color = [82, 88, 98, 255];
                    labels[idx] = "Rocha".to_string();
                }
            }

            let mut final_color = base_color;
            if solid_grid[idx] && selected_ore.is_some() {
                if world_y < selected_min_y || world_y > selected_max_y {
                    stats.rejected_altitude += 1;
                } else {
                    let exposed = (px_x > 0 && !solid_grid[idx - 1])
                        || (px_x + 1 < width && !solid_grid[idx + 1])
                        || (px_y > 0 && !solid_grid[idx - width])
                        || (px_y + 1 < height && !solid_grid[idx + width]);
                    if (selected_avoid_air && exposed) || (selected_require_air && !exposed) {
                        stats.rejected_air += 1;
                    } else {
                        let tri_weight = if let Some(peak) = selected_peak {
                            let span = (peak - selected_min_y)
                                .abs()
                                .max((selected_max_y - peak).abs())
                                .max(1) as f32;
                            (1.0 - (world_y - peak).abs() as f32 / span).max(0.0)
                        } else {
                            1.0
                        };
                        let h = preview_hash(seed, world_x / 2, world_y / 2, slice_z);
                        if h < selected_density * tri_weight {
                            stats.placed_voxels += 1;
                            final_color = [242, 181, 68, 255];
                            if let Some(ore) = selected_ore {
                                labels[idx] = ore.name().to_string();
                            }
                        }
                    }
                }
            }

            let p = idx * 4;
            rgba[p..p + 4].copy_from_slice(&final_color);
        }
    }

    Arc::new(OrePreviewMap {
        width,
        height,
        rgba,
        stats,
        origin_x,
        slice_z,
        labels,
    })
}

fn preview_hash(seed: u32, x: i32, y: i32, z: i32) -> f32 {
    let mut value = seed
        ^ (x as u32).wrapping_mul(0x9E37_79B9)
        ^ (y as u32).wrapping_mul(0x85EB_CA6B)
        ^ (z as u32).wrapping_mul(0xC2B2_AE35);
    value = (value ^ 61) ^ (value >> 16);
    value = value.wrapping_add(value << 3);
    value ^= value >> 4;
    value = value.wrapping_mul(0x27D4_EB2D);
    value ^= value >> 15;
    (value & 0x00FF_FFFF) as f32 / 16_777_216.0
}
