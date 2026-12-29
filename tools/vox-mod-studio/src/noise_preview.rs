use vox_vpack::{
    BIOME_MAX_HEIGHT, BIOME_MIN_HEIGHT, BiomeDefinition, BiomeGlobals, BiomeNoiseLayer,
    CompiledNoiseGraphs, GraphEvalContext, NOISE_GRAPH_INVALID_ID, NoiseGraphDocument,
    biome_height, compile_noise_graphs, eval_graph_value_cpu, worldgen_column_cpu,
    worldgen_column_topographic_cpu,
};

use crate::model::ModProject;

const UNREACHABLE_CLIMATE: [f32; 2] = [1.0e6; 2];
const EMPTY_PROJECT_HEIGHT: f32 = 32.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoisePreviewMode {
    IsolatedBiome,
    MultiBiomeWorld,
    SelectedGraph,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseColorMap {
    Topographic,
    Grayscale,
}

#[derive(Clone, Debug)]
pub struct NoisePreviewParams {
    pub width: u32,
    pub height: u32,
    pub cross_section_height: u32,
    pub seed: u32,
    pub center_x: f32,
    pub center_z: f32,
    pub scale_blocks_per_pixel: f32,
    pub mode: NoisePreviewMode,
    pub color_map: NoiseColorMap,
    pub show_contours: bool,
    pub selected_graph_id: Option<String>,
    pub graph_context_base_height: f32,
    pub graph_context_eroded_height: f32,
    pub graph_context_temperature: f32,
    pub graph_context_humidity: f32,
}

impl Default for NoisePreviewParams {
    fn default() -> Self {
        Self {
            width: 256,
            height: 256,
            cross_section_height: 96,
            seed: 1337,
            center_x: 0.0,
            center_z: 0.0,
            scale_blocks_per_pixel: 2.0,
            mode: NoisePreviewMode::IsolatedBiome,
            color_map: NoiseColorMap::Topographic,
            show_contours: true,
            selected_graph_id: None,
            graph_context_base_height: 0.25,
            graph_context_eroded_height: 0.25,
            graph_context_temperature: 0.0,
            graph_context_humidity: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct NoisePreviewOutput {
    pub width: u32,
    pub height: u32,
    pub bgra_2d: Vec<u8>,
    pub cross_section_width: u32,
    pub cross_section_height: u32,
    pub bgra_cross_section: Vec<u8>,
    pub min_height: f32,
    pub max_height: f32,
    pub mean_height: f32,
}

pub(crate) struct BiomeColumnSampler {
    selected_biome_index: usize,
    mode: NoisePreviewMode,
    globals: BiomeGlobals,
    biome_definitions: Vec<BiomeDefinition>,
    noise_layers: Vec<BiomeNoiseLayer>,
    compiled_graphs: Option<CompiledNoiseGraphs>,
}

impl BiomeColumnSampler {
    pub(crate) fn new(
        project: &ModProject,
        selected_biome_index: usize,
        params: &NoisePreviewParams,
    ) -> Self {
        let compiled_graphs = compile_project_graphs(project);
        let (globals, biome_definitions, noise_layers) =
            build_vpack_biomes_with_graphs(project, params.seed, compiled_graphs.as_ref());
        Self {
            selected_biome_index: selected_biome_index
                .min(biome_definitions.len().saturating_sub(1)),
            mode: params.mode,
            globals,
            biome_definitions,
            noise_layers,
            compiled_graphs,
        }
    }

    pub(crate) fn sample(&self, world_position: [f32; 2]) -> (f32, usize) {
        let Some(selected_biome) = self.biome_definitions.get(self.selected_biome_index) else {
            return (EMPTY_PROJECT_HEIGHT, 0);
        };
        if self.mode != NoisePreviewMode::MultiBiomeWorld {
            let height = biome_height(
                *selected_biome,
                self.selected_biome_index as u32,
                self.globals.semente,
                world_position,
                &self.noise_layers,
            )
            .clamp(BIOME_MIN_HEIGHT, BIOME_MAX_HEIGHT);
            return (height, self.selected_biome_index);
        }
        let [world_x, world_z] = world_position.map(|coordinate| coordinate.round() as i32);
        let (height, biome_index) = match self.compiled_graphs.as_ref() {
            Some(compiled) if self.globals.terrain_graph_id != NOISE_GRAPH_INVALID_ID => {
                let (height, biome_index, _) = worldgen_column_topographic_cpu(
                    self.globals,
                    &self.biome_definitions,
                    &self.noise_layers,
                    compiled,
                    world_x,
                    world_z,
                );
                (height, biome_index)
            }
            _ => worldgen_column_cpu(
                self.globals,
                &self.biome_definitions,
                &self.noise_layers,
                world_x,
                world_z,
            ),
        };
        (
            height as f32,
            (biome_index as usize).min(self.biome_definitions.len() - 1),
        )
    }
}

pub fn generate_graph_preview(
    project: &ModProject,
    graph_id: &str,
    params: &NoisePreviewParams,
) -> Result<NoisePreviewOutput, String> {
    let documents: Vec<NoiseGraphDocument> = project
        .worldgen_graphs
        .iter()
        .map(|graph| graph.document.clone())
        .collect();
    let compiled = compile_noise_graphs(&documents).map_err(|err| err.to_string())?;
    if compiled.find_graph_id(graph_id) == NOISE_GRAPH_INVALID_ID {
        return Err(format!("grafo '{}' nao encontrado", graph_id));
    }
    let mut graph_params = params.clone();
    graph_params.mode = NoisePreviewMode::SelectedGraph;
    graph_params.selected_graph_id = Some(graph_id.to_string());
    Ok(generate_noise_preview(project, 0, &graph_params))
}

pub fn generate_noise_preview(
    project: &ModProject,
    selected_biome_index: usize,
    params: &NoisePreviewParams,
) -> NoisePreviewOutput {
    let width = params.width.max(16);
    let height = params.height.max(16);
    let cross_h = params.cross_section_height.max(32);

    let sampler = BiomeColumnSampler::new(project, selected_biome_index, params);
    let clamped_index = sampler.selected_biome_index;
    let selected_graph_index = params
        .selected_graph_id
        .as_deref()
        .and_then(|id| sampler.compiled_graphs.as_ref().map(|c| c.find_graph_id(id)))
        .unwrap_or(NOISE_GRAPH_INVALID_ID);

    let pixel_count = (width as usize) * (height as usize);
    let mut heights = vec![32.0f32; pixel_count];
    let mut biome_ids = vec![clamped_index as u32; pixel_count];

    let mut min_height = f32::INFINITY;
    let mut max_height = f32::NEG_INFINITY;
    let mut sum_height = 0.0f64;

    let half_w = width as f32 * 0.5;
    let half_h = height as f32 * 0.5;
    let scale = params.scale_blocks_per_pixel.max(0.1);

    for py in 0..height {
        let wz = params.center_z + (py as f32 - half_h) * scale;
        for px in 0..width {
            let wx = params.center_x + (px as f32 - half_w) * scale;
            let (h, b_id) = match params.mode {
                NoisePreviewMode::IsolatedBiome | NoisePreviewMode::MultiBiomeWorld => {
                    let (column_height, column_biome) = sampler.sample([wx, wz]);
                    (column_height, column_biome as u32)
                }
                NoisePreviewMode::SelectedGraph => {
                    if let Some(compiled) = sampler.compiled_graphs.as_ref()
                        && selected_graph_index != NOISE_GRAPH_INVALID_ID
                    {
                        let context = GraphEvalContext {
                            raw_x: wx,
                            raw_z: wz,
                            warped_x: wx,
                            warped_z: wz,
                            base_height: params.graph_context_base_height,
                            eroded_height: params.graph_context_eroded_height,
                            temperature: params.graph_context_temperature,
                            humidity: params.graph_context_humidity,
                            ..GraphEvalContext::default()
                        };
                        let value =
                            eval_graph_value_cpu(compiled, selected_graph_index, params.seed, context);
                        (value, 0)
                    } else {
                        (0.0, 0)
                    }
                }
            };
            let idx = (py as usize) * (width as usize) + (px as usize);
            heights[idx] = h;
            biome_ids[idx] = b_id;
            min_height = min_height.min(h);
            max_height = max_height.max(h);
            sum_height += h as f64;
        }
    }

    if !min_height.is_finite() {
        min_height = 0.0;
        max_height = 64.0;
    }
    let span = (max_height - min_height).max(1.0);
    let mean_height = (sum_height / pixel_count as f64) as f32;

    let mut bgra_2d = vec![0u8; pixel_count * 4];
    for py in 0..height {
        for px in 0..width {
            let idx = (py as usize) * (width as usize) + (px as usize);
            let h = heights[idx];
            let norm = ((h - min_height) / span).clamp(0.0, 1.0);

            let mut rgb = match params.mode {
                NoisePreviewMode::IsolatedBiome | NoisePreviewMode::SelectedGraph => {
                    match params.color_map {
                        NoiseColorMap::Grayscale => {
                            let v = (norm * 255.0) as u8;
                            [v, v, v]
                        }
                        NoiseColorMap::Topographic => topographic_ramp(norm),
                    }
                }
                NoisePreviewMode::MultiBiomeWorld => {
                    let base = biome_tint(biome_ids[idx]);
                    let shade = 0.45 + 0.55 * norm;
                    [
                        (base[0] as f32 * shade).clamp(0.0, 255.0) as u8,
                        (base[1] as f32 * shade).clamp(0.0, 255.0) as u8,
                        (base[2] as f32 * shade).clamp(0.0, 255.0) as u8,
                    ]
                }
            };

            if params.show_contours {
                let band = (h / 4.0).fract().abs();
                if band < 0.06 {
                    rgb[0] = rgb[0].saturating_sub(36);
                    rgb[1] = rgb[1].saturating_sub(36);
                    rgb[2] = rgb[2].saturating_sub(36);
                }
            }

            if py == height / 2 {
                rgb = [
                    rgb[0].saturating_add(45),
                    rgb[1].saturating_sub(20),
                    rgb[2].saturating_sub(20),
                ];
            }

            let out = idx * 4;
            bgra_2d[out] = rgb[2];
            bgra_2d[out + 1] = rgb[1];
            bgra_2d[out + 2] = rgb[0];
            bgra_2d[out + 3] = 255;
        }
    }

    let bgra_cross_section = render_cross_section(
        project,
        clamped_index,
        params.mode,
        &heights,
        width,
        height,
        cross_h,
        min_height,
        max_height,
    );

    NoisePreviewOutput {
        width,
        height,
        bgra_2d,
        cross_section_width: width,
        cross_section_height: cross_h,
        bgra_cross_section,
        min_height,
        max_height,
        mean_height,
    }
}

pub fn build_vpack_biomes(
    project: &ModProject,
    seed_override: u32,
) -> (BiomeGlobals, Vec<BiomeDefinition>, Vec<BiomeNoiseLayer>) {
    let compiled_graphs = compile_project_graphs(project);
    build_vpack_biomes_with_graphs(project, seed_override, compiled_graphs.as_ref())
}

pub(crate) fn compile_project_graphs(project: &ModProject) -> Option<CompiledNoiseGraphs> {
    if project.worldgen_graphs.is_empty() {
        return None;
    }
    let documents: Vec<NoiseGraphDocument> = project
        .worldgen_graphs
        .iter()
        .map(|graph| graph.document.clone())
        .collect();
    compile_noise_graphs(&documents).ok()
}

pub(crate) fn build_vpack_biomes_with_graphs(
    project: &ModProject,
    seed_override: u32,
    compiled_graphs: Option<&CompiledNoiseGraphs>,
) -> (BiomeGlobals, Vec<BiomeDefinition>, Vec<BiomeNoiseLayer>) {
    let wg = project.manifest.worldgen.clone().unwrap_or_default();
    let mut defs = Vec::with_capacity(project.biomes.len());
    let mut layers = Vec::new();
    for biome in &project.biomes {
        let layer_start = layers.len() as u32;
        for layer in &biome.layers {
            layers.push(BiomeNoiseLayer {
                amplitude: layer.amplitude,
                frequencia: layer.frequency,
                oitavas: layer.octaves.clamp(1, 8),
                tipo: layer.noise_type.to_vpack_u32(),
                operacao: layer.op.to_vpack_u32(),
                ..BiomeNoiseLayer::default()
            });
        }
        defs.push(BiomeDefinition {
            centro_climatico: if biome.is_underground {
                UNREACHABLE_CLIMATE
            } else {
                [biome.temperature, biome.humidity]
            },
            altura_base: biome.base_height,
            bloco_superficie: 1,
            bloco_subsuperficie: 2,
            bloco_profundo: 3,
            profundidade_subsuperficie: biome.subsurface_depth,
            layer_start,
            layer_count: biome.layers.len() as u32,
            flags: 0,
            plant_block_id: 0,
            packed_structures: 0,
            generator_type_id: 0,
            custom_params_size: 0,
            custom_params_address: 0,
            altura_ideal: biome.ideal_height,
            peso_altura: biome.height_weight,
            cave_depth_range: biome.cave_depth,
        });
    }
    let lookup_graph = |name: &str| -> u32 {
        if name.trim().is_empty() {
            return NOISE_GRAPH_INVALID_ID;
        }
        compiled_graphs
            .map(|compiled| compiled.find_graph_id(name.trim()))
            .unwrap_or(NOISE_GRAPH_INVALID_ID)
    };
    let globals = BiomeGlobals {
        semente: seed_override,
        num_biomas: defs.len() as u32,
        num_camadas_total: layers.len() as u32,
        forca_distorcao: wg.distortion_strength,
        limiar_transicao: wg.transition_threshold,
        frequencia_temperatura: wg.temperature_frequency,
        frequencia_umidade: wg.humidity_frequency,
        offset_mundial: wg.world_offset,
        terrain_graph_id: lookup_graph(&wg.terrain_graph),
        erosion_graph_id: lookup_graph(&wg.erosion_graph),
        temperature_graph_id: lookup_graph(&wg.temperature_graph),
        humidity_graph_id: lookup_graph(&wg.humidity_graph),
        sea_level: wg.sea_level,
        lapse_rate: wg.lapse_rate,
        height_scale: wg.height_scale,
        cliff_slope_threshold: wg.cliff_slope_threshold,
        ..BiomeGlobals::default()
    };
    (globals, defs, layers)
}

fn render_cross_section(
    project: &ModProject,
    biome_index: usize,
    mode: NoisePreviewMode,
    heights: &[f32],
    width: u32,
    height: u32,
    cross_h: u32,
    min_h: f32,
    max_h: f32,
) -> Vec<u8> {
    let mut bgra = vec![0u8; (width as usize) * (cross_h as usize) * 4];
    for chunk in bgra.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&[34, 28, 24, 255]);
    }

    let row_y = (height / 2) as usize;
    if mode == NoisePreviewMode::SelectedGraph {
        let span = (max_h - min_h).max(1e-4);
        let ref_norm = if min_h < 0.0 && max_h > 0.0 {
            ((0.0 - min_h) / span).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let ref_py = ((1.0 - ref_norm) * (cross_h.saturating_sub(1) as f32)).round() as u32;
        for px in 0..width {
            let val = heights[row_y * (width as usize) + (px as usize)];
            let norm = ((val - min_h) / span).clamp(0.0, 1.0);
            let fill_top = ((1.0 - norm) * (cross_h.saturating_sub(1) as f32)).round() as u32;
            let top_rgb = topographic_ramp(norm);
            for py in 0..cross_h {
                let idx = ((py as usize) * (width as usize) + (px as usize)) * 4;
                if py == ref_py {
                    bgra[idx] = 110;
                    bgra[idx + 1] = 200;
                    bgra[idx + 2] = 235;
                    bgra[idx + 3] = 255;
                } else if py >= fill_top {
                    let shade = if py <= fill_top + 1 { 1.0 } else { 0.68 };
                    bgra[idx] = (top_rgb[2] as f32 * shade).clamp(0.0, 255.0) as u8;
                    bgra[idx + 1] = (top_rgb[1] as f32 * shade).clamp(0.0, 255.0) as u8;
                    bgra[idx + 2] = (top_rgb[0] as f32 * shade).clamp(0.0, 255.0) as u8;
                    bgra[idx + 3] = 255;
                }
            }
        }
        return bgra;
    }

    let biome = project.biomes.get(biome_index);
    let surface_col = biome
        .map(|b| rgba_to_u8(project.block_preview_color(&b.surface_block)))
        .unwrap_or([92, 168, 76]);
    let sub_col = biome
        .map(|b| rgba_to_u8(project.block_preview_color(&b.subsurface_block)))
        .unwrap_or([136, 98, 66]);
    let deep_col = biome
        .map(|b| rgba_to_u8(project.block_preview_color(&b.deep_block)))
        .unwrap_or([120, 126, 134]);
    let sub_depth = biome.map(|b| b.subsurface_depth as f32).unwrap_or(8.0);
    let base_h = biome.map(|b| b.base_height).unwrap_or(32.0);

    let y_min = (min_h - 6.0).max(0.0);
    let y_max = (max_h + 6.0).max(y_min + 12.0);
    let y_span = (y_max - y_min).max(1.0);
    let row_y = (height / 2) as usize;

    for px in 0..width {
        let terrain_h = heights[row_y * (width as usize) + (px as usize)];
        for py in 0..cross_h {
            let world_y = y_max - (py as f32 / (cross_h as f32 - 1.0)) * y_span;
            let idx = ((py as usize) * (width as usize) + (px as usize)) * 4;
            if world_y <= terrain_h {
                let depth = terrain_h - world_y;
                let rgb = if depth < 1.5 {
                    surface_col
                } else if depth < sub_depth {
                    sub_col
                } else {
                    deep_col
                };
                bgra[idx] = rgb[2];
                bgra[idx + 1] = rgb[1];
                bgra[idx + 2] = rgb[0];
                bgra[idx + 3] = 255;
            } else if (world_y - base_h).abs() < (y_span / cross_h as f32) * 0.7 {
                bgra[idx] = 220;
                bgra[idx + 1] = 200;
                bgra[idx + 2] = 80;
                bgra[idx + 3] = 255;
            }
        }
    }

    bgra
}

fn rgba_to_u8(rgba: [f32; 4]) -> [u8; 3] {
    [
        (rgba[0].clamp(0.0, 1.0) * 255.0) as u8,
        (rgba[1].clamp(0.0, 1.0) * 255.0) as u8,
        (rgba[2].clamp(0.0, 1.0) * 255.0) as u8,
    ]
}

fn topographic_ramp(t: f32) -> [u8; 3] {
    let stops: &[(f32, [f32; 3])] = &[
        (0.00, [32.0, 68.0, 130.0]),
        (0.25, [58.0, 138.0, 96.0]),
        (0.55, [142.0, 184.0, 88.0]),
        (0.80, [166.0, 132.0, 96.0]),
        (1.00, [240.0, 244.0, 250.0]),
    ];
    for window in stops.windows(2) {
        let (t0, c0) = window[0];
        let (t1, c1) = window[1];
        if t >= t0 && t <= t1 {
            let local = (t - t0) / (t1 - t0).max(1e-5);
            return [
                (c0[0] + (c1[0] - c0[0]) * local) as u8,
                (c0[1] + (c1[1] - c0[1]) * local) as u8,
                (c0[2] + (c1[2] - c0[2]) * local) as u8,
            ];
        }
    }
    [240, 244, 250]
}

fn biome_tint(biome_id: u32) -> [u8; 3] {
    const PALETTE: &[[u8; 3]] = &[
        [96, 178, 86],
        [218, 194, 118],
        [152, 160, 172],
        [192, 224, 242],
        [98, 138, 108],
        [188, 126, 152],
        [206, 144, 92],
    ];
    PALETTE[(biome_id as usize) % PALETTE.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::load_mod_directory;
    use std::path::Path;

    #[test]
    fn noise_preview_is_deterministic_and_non_flat() {
        let core_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        let project = load_mod_directory(&core_dir).expect("carregar mods/core");
        let params = NoisePreviewParams {
            width: 64,
            height: 64,
            cross_section_height: 32,
            ..NoisePreviewParams::default()
        };
        let surface_biome_index = project
            .biomes
            .iter()
            .position(|biome| !biome.is_underground)
            .expect("bioma de superfície");
        let out_a = generate_noise_preview(&project, surface_biome_index, &params);
        let out_b = generate_noise_preview(&project, surface_biome_index, &params);
        assert_eq!(out_a.bgra_2d, out_b.bgra_2d);
        assert_eq!(out_a.bgra_2d.len(), 64 * 64 * 4);
        assert_eq!(out_a.bgra_cross_section.len(), 64 * 32 * 4);
        assert!(out_a.max_height > out_a.min_height);
    }
}
