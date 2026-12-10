use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, IndexPath};
use gpui_kit::*;

use crate::gl_renderer::{GlSceneRenderer, OrbitCamera};
use crate::io::{export_vmod_file, load_mod_directory, load_vmod_file, save_mod_directory};
use crate::model::{
    BiomeAsset, BlockAsset, BlockMeshSpec, ModProject, ProceduralStructureAsset, ScriptAsset,
    ScriptLanguage, StaticStructureAsset, ValidationIssue, ValidationSeverity, WorldgenConfig,
    WorldgenScriptAsset, extract_slang_implementations, validate_project,
};
use crate::noise_preview::{NoisePreviewOutput, NoisePreviewParams, generate_noise_preview};
use crate::slang_validator::{
    slang_biome_generator_template, slang_world_pipeline_template, validate_worldgen_slang,
};
use crate::ui::biomes_tab::render_biomes_tab;
use crate::ui::blocks_tab::render_blocks_tab;
use crate::ui::manifest_tab::render_manifest_tab;
use crate::ui::scripts_tab::render_scripts_tab;
use crate::ui::structures_tab::render_structures_tab;
use crate::ui::viewport_image::{
    ViewportImageCache, bgra_to_render_image, rgba_to_render_image,
};
use crate::voxel_picker::{StructureHistory, VoxelPickHit, VoxelTool};
use crate::wasm_compiler::{compile_script_to_wasm, starter_template};
use crate::wasm_simulator::{
    SIM_EVENT_SPAWNED, SIM_EVENT_TICK, SIM_EVENT_VOXEL_BROKEN, SIM_EVENT_VOXEL_REPLACED,
    SimRunContext, StudioWasmSimulator, apply_emitted_to_canvas, apply_mutations_to_canvas,
    build_block_table,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectedStructureKind {
    Static(usize),
    Procedural(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptEditorMode {
    Wasm,
    WorldgenSlang,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioTab {
    Blocks = 0,
    Biomes = 1,
    Structures = 2,
    Scripts = 3,
    Manifest = 4,
}

impl StudioTab {
    pub fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Blocks,
            1 => Self::Biomes,
            2 => Self::Structures,
            3 => Self::Scripts,
            _ => Self::Manifest,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragMode {
    None,
    OrbitBlock,
    OrbitStructure,
    PanStructure,
    OrbitBiomeChunk,
    PanBiomeChunk,
}

pub struct BiomeLayerInputs {
    pub name: Entity<InputState>,
    pub amplitude: Entity<InputState>,
    pub frequency: Entity<InputState>,
    pub octaves: Entity<InputState>,
}

pub struct BiomeSpawnInputs {
    pub chance: Entity<InputState>,
    pub min_y: Entity<InputState>,
    pub max_y: Entity<InputState>,
}

pub struct VoxModStudioApp {
    pub project: ModProject,
    pub saved_blocks: Vec<BlockAsset>,
    pub saved_biomes: Vec<BiomeAsset>,
    pub saved_static_structures: Vec<StaticStructureAsset>,
    pub saved_procedural_structures: Vec<ProceduralStructureAsset>,
    pub saved_scripts: Vec<ScriptAsset>,

    pub active_tab: StudioTab,
    pub selected_block_index: usize,
    pub selected_biome_index: usize,
    pub selected_structure_index: usize,
    pub selected_structure: SelectedStructureKind,
    pub selected_script_index: usize,
    pub script_compiling: bool,
    pub suppress_script_editor_sync: bool,
    pub wasm_simulator: Option<StudioWasmSimulator>,
    pub sim_canvas: Option<StaticStructureAsset>,
    pub gameplay_mode: bool,
    pub gameplay_snapshot: Option<StaticStructureAsset>,
    pub gameplay_right_press_pos: Option<Point<Pixels>>,
    pub sim_tick_playing: bool,
    pub sim_tick_period_ms: u32,
    pub sim_tick_count: u64,
    pub sim_tick_generation: u64,
    pub sim_seed: u32,
    pub sim_event_logs: Vec<String>,
    pub root_focus_handle: FocusHandle,
    pub status_message: String,
    pub validation_issues: Vec<ValidationIssue>,

    pub gl_renderer: Option<GlSceneRenderer>,
    pub block_camera: OrbitCamera,
    pub structure_camera: OrbitCamera,
    pub biome_chunk_camera: OrbitCamera,

    pub block_viewport_cache: ViewportImageCache,
    pub structure_viewport_cache: ViewportImageCache,
    pub biome_chunk_cache: ViewportImageCache,
    pub noise_2d_cache: ViewportImageCache,
    pub noise_cross_cache: ViewportImageCache,

    pub texture_thumbnails: BTreeMap<String, Arc<RenderImage>>,
    pub block_icons: BTreeMap<String, Arc<RenderImage>>,
    pub structure_thumbnails: BTreeMap<String, Arc<RenderImage>>,
    pub thumbnails_dirty: bool,

    pub block_preview_dirty: bool,
    pub structure_preview_dirty: bool,
    pub noise_dirty: bool,
    pub biome_chunk_mesh_dirty: bool,
    pub biome_chunk_render_dirty: bool,

    pub noise_params: NoisePreviewParams,
    pub last_noise_stats: Option<(f32, f32, f32)>,

    pub active_tool: VoxelTool,
    pub brush_block: Option<String>,
    pub mirror_x: bool,
    pub mirror_z: bool,
    pub active_slice_y: Option<u32>,
    pub hover_hit: Option<VoxelPickHit>,
    pub box_start: Option<[i32; 3]>,
    pub structure_history: StructureHistory,

    pub drag_mode: DragMode,
    pub last_pointer_pos: Option<Point<Pixels>>,
    pub structure_viewport_bounds: Bounds<Pixels>,
    pub active_texture_slot: usize,

    pub manifest_id_input: Entity<InputState>,
    pub manifest_name_input: Entity<InputState>,
    pub manifest_version_input: Entity<InputState>,
    pub manifest_wg_pipeline_input: Entity<InputState>,
    pub manifest_wg_default_gen_input: Entity<InputState>,

    pub block_name_input: Entity<InputState>,
    pub block_filter_input: Entity<InputState>,
    pub texture_filter_input: Entity<InputState>,
    pub block_inset_input: Entity<InputState>,
    pub mesh_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub emission_color_picker: Entity<ColorPickerState>,

    pub biome_name_input: Entity<InputState>,
    pub biome_filter_input: Entity<InputState>,
    pub biome_temp_input: Entity<InputState>,
    pub biome_hum_input: Entity<InputState>,
    pub biome_base_height_input: Entity<InputState>,
    pub biome_sub_depth_input: Entity<InputState>,
    pub biome_generator_input: Entity<InputState>,
    pub biome_custom_param_inputs: Vec<Entity<InputState>>,
    pub noise_seed_input: Entity<InputState>,
    pub noise_cam_x_input: Entity<InputState>,
    pub noise_cam_z_input: Entity<InputState>,
    pub noise_scale_input: Entity<InputState>,
    pub biome_layer_inputs: Vec<BiomeLayerInputs>,
    pub biome_spawn_inputs: Vec<BiomeSpawnInputs>,
    biome_dynamic_subscriptions: Vec<Subscription>,

    pub structure_name_input: Entity<InputState>,
    pub structure_block_filter_input: Entity<InputState>,
    pub struct_size_x_input: Entity<InputState>,
    pub struct_size_y_input: Entity<InputState>,
    pub struct_size_z_input: Entity<InputState>,
    pub struct_anchor_x_input: Entity<InputState>,
    pub struct_anchor_y_input: Entity<InputState>,
    pub struct_anchor_z_input: Entity<InputState>,
    pub sim_tick_period_input: Entity<InputState>,
    pub proc_palette_key_input: Entity<InputState>,
    pub proc_palette_block_input: Entity<InputState>,
    pub proc_param_key_input: Entity<InputState>,
    pub proc_param_value_input: Entity<InputState>,

    pub script_filter_input: Entity<InputState>,
    pub script_name_input: Entity<InputState>,
    pub script_code_editor: Entity<EditorState>,
    pub script_editor_mode: ScriptEditorMode,
    pub selected_worldgen_script_index: usize,
    pub saved_worldgen_scripts: Vec<WorldgenScriptAsset>,
    pub worldgen_validating: bool,

    _subscriptions: Vec<Subscription>,
}

impl VoxModStudioApp {
    pub fn new(
        initial_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (project, status_message) = load_initial_project(initial_path);
        let saved_blocks = project.blocks.clone();
        let saved_biomes = project.biomes.clone();
        let saved_static_structures = project.static_structures.clone();
        let saved_procedural_structures = project.procedural_structures.clone();
        let saved_scripts = project.scripts.clone();
        let saved_worldgen_scripts = project.worldgen_scripts.clone();
        let initial_brush = project.blocks.first().map(|b| b.name.clone());
        let initial_struct_size = project
            .static_structures
            .first()
            .map(|s| s.size)
            .unwrap_or([5, 5, 5]);
        let initial_seed = project
            .manifest
            .worldgen
            .as_ref()
            .map(|w| w.seed)
            .unwrap_or(1337);

        let gl_renderer = match GlSceneRenderer::create(512, 512) {
            Ok(renderer) => Some(renderer),
            Err(err) => {
                tracing::warn!("Falha ao inicializar OpenGL offscreen: {}", err);
                None
            }
        };

        let validation_issues = validate_project(&project);
        let mut noise_params = NoisePreviewParams::default();
        noise_params.seed = initial_seed;

        let manifest_id_input = cx.new(|cx| InputState::new(window, cx));
        let manifest_name_input = cx.new(|cx| InputState::new(window, cx));
        let manifest_version_input = cx.new(|cx| InputState::new(window, cx));

        let block_name_input = cx.new(|cx| InputState::new(window, cx));
        let block_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar blocos..."));
        let texture_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar texturas..."));
        let block_inset_input = cx.new(|cx| InputState::new(window, cx));
        let mesh_items = build_mesh_select_items(&project);
        let mesh_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(mesh_items),
                Some(IndexPath::default()),
                window,
                cx,
            )
            .searchable(true)
        });
        let emission_color_picker = cx.new(|cx| ColorPickerState::new(window, cx));

        let biome_name_input = cx.new(|cx| InputState::new(window, cx));
        let biome_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Buscar bioma..."));
        let biome_temp_input = cx.new(|cx| InputState::new(window, cx));
        let biome_hum_input = cx.new(|cx| InputState::new(window, cx));
        let biome_base_height_input = cx.new(|cx| InputState::new(window, cx));
        let biome_sub_depth_input = cx.new(|cx| InputState::new(window, cx));
        let biome_generator_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("(padrao do mod)"));
        let manifest_wg_pipeline_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("ex.: core:CoreClimatePipeline"));
        let manifest_wg_default_gen_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("ex.: core:CoreLayeredBiomeGen"));
        let noise_seed_input = cx.new(|cx| InputState::new(window, cx));
        let noise_cam_x_input = cx.new(|cx| InputState::new(window, cx));
        let noise_cam_z_input = cx.new(|cx| InputState::new(window, cx));
        let noise_scale_input = cx.new(|cx| InputState::new(window, cx));

        let structure_name_input = cx.new(|cx| InputState::new(window, cx));
        let structure_block_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar bloco..."));
        let struct_size_x_input = cx.new(|cx| InputState::new(window, cx));
        let struct_size_y_input = cx.new(|cx| InputState::new(window, cx));
        let struct_size_z_input = cx.new(|cx| InputState::new(window, cx));
        let struct_anchor_x_input = cx.new(|cx| InputState::new(window, cx));
        let struct_anchor_y_input = cx.new(|cx| InputState::new(window, cx));
        let struct_anchor_z_input = cx.new(|cx| InputState::new(window, cx));
        let sim_tick_period_input =
            cx.new(|cx| InputState::new(window, cx).default_value("500").placeholder("ms"));
        let proc_palette_key_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("chave (ex: main)"));
        let proc_palette_block_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("bloco (ex: core:pedra)"));
        let proc_param_key_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("param (ex: height)"));
        let proc_param_value_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("valor (ex: 6.0)"));
        let root_focus_handle = cx.focus_handle();

        let script_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar scripts..."));
        let script_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("nome_script"));
        let script_code_editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false);
            if let Some(first) = project.scripts.first() {
                editor.set_highlighter(first.language.tree_sitter_name(), cx);
            } else {
                editor.set_highlighter("rust", cx);
            }
            editor
        });

        let subscriptions = vec![
            cx.subscribe(&manifest_id_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if this.project.manifest.id != val {
                        this.project.manifest.id = val;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&manifest_name_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if this.project.manifest.name != val {
                        this.project.manifest.name = val;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(
                &manifest_version_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().to_string();
                        if this.project.manifest.version != val {
                            this.project.manifest.version = val;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(&block_name_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                        if blk.name != val {
                            blk.name = val;
                            this.mark_project_dirty();
                            this.thumbnails_dirty = true;
                            cx.notify();
                        }
                    }
                }
            }),
            cx.subscribe(&block_filter_input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&texture_filter_input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&block_inset_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                        if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                            if let BlockMeshSpec::BuiltinInsetCube { inset } = &mut blk.mesh {
                                *inset = v.clamp(0.0, 0.49);
                                this.mark_project_dirty();
                                this.block_preview_dirty = true;
                                cx.notify();
                            }
                        }
                    }
                }
            }),
            cx.subscribe(
                &mesh_select,
                |this, _, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
                    let SelectEvent::Confirm(Some(choice)) = event else {
                        return;
                    };
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                        blk.mesh = match choice.as_ref() {
                            "builtin:cube" => BlockMeshSpec::BuiltinCube,
                            "builtin:cross" => BlockMeshSpec::BuiltinCross,
                            "builtin:inset_cube" => BlockMeshSpec::BuiltinInsetCube { inset: 0.0625 },
                            other => BlockMeshSpec::Vmesh(other.to_string()),
                        };
                        this.mark_project_dirty();
                        this.block_preview_dirty = true;
                        this.thumbnails_dirty = true;
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &emission_color_picker,
                |this, _, event: &ColorPickerEvent, cx| {
                    let ColorPickerEvent::Change(color_opt) = event;
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                        if let Some(hsla) = color_opt {
                            let rgba = Rgba::from(*hsla);
                            blk.emission = [rgba.r, rgba.g, rgba.b];
                        } else {
                            blk.emission = [0.0, 0.0, 0.0];
                        }
                        this.mark_project_dirty();
                        this.block_preview_dirty = true;
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(&biome_name_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    if let Some(bio) = this.project.biomes.get_mut(this.selected_biome_index) {
                        if bio.name != val {
                            bio.name = val;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                }
            }),
            cx.subscribe(&biome_filter_input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&biome_temp_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                        if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index) {
                            b.temperature = v.clamp(-1.0, 1.0);
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                }
            }),
            cx.subscribe(&biome_hum_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                        if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index) {
                            b.humidity = v.clamp(-1.0, 1.0);
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                }
            }),
            cx.subscribe(
                &biome_base_height_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                            if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index)
                            {
                                b.base_height = v.clamp(1.0, 256.0);
                                this.mark_project_dirty();
                                this.mark_biome_visuals_dirty();
                                cx.notify();
                            }
                        }
                    }
                },
            ),
            cx.subscribe(
                &biome_sub_depth_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<u32>() {
                            if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index)
                            {
                                b.subsurface_depth = v.min(64);
                                this.mark_project_dirty();
                                this.mark_biome_visuals_dirty();
                                cx.notify();
                            }
                        }
                    }
                },
            ),
            cx.subscribe(&noise_seed_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<u32>() {
                        this.noise_params.seed = v;
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        wg.seed = v;
                        this.mark_biome_visuals_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&noise_cam_x_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                        this.noise_params.center_x = v;
                        this.mark_biome_visuals_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&noise_cam_z_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                        this.noise_params.center_z = v;
                        this.mark_biome_visuals_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&noise_scale_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                        this.noise_params.scale_blocks_per_pixel = v.clamp(0.25, 32.0);
                        this.noise_dirty = true;
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(
                &structure_name_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().to_string();
                        if let Some(s) = this
                            .project
                            .static_structures
                            .get_mut(this.selected_structure_index)
                        {
                            if s.name != val {
                                s.name = val;
                                this.mark_project_dirty();
                                this.thumbnails_dirty = true;
                                cx.notify();
                            }
                        }
                    }
                },
            ),
            cx.subscribe(
                &structure_block_filter_input,
                |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(&struct_size_x_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<u32>() {
                        this.resize_selected_structure_axis(0, v);
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&struct_size_y_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<u32>() {
                        this.resize_selected_structure_axis(1, v);
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&struct_size_z_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Ok(v) = state.read(cx).value().trim().parse::<u32>() {
                        this.resize_selected_structure_axis(2, v);
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(
                &struct_anchor_x_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<i32>() {
                            this.set_selected_structure_anchor_axis(0, v);
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &struct_anchor_y_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<i32>() {
                            this.set_selected_structure_anchor_axis(1, v);
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &struct_anchor_z_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<i32>() {
                            this.set_selected_structure_anchor_axis(2, v);
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &sim_tick_period_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(ms) = state.read(cx).value().trim().parse::<u32>() {
                            let clamped = ms.clamp(50, 60_000);
                            this.sim_tick_period_ms = clamped;
                            match this.selected_structure {
                                SelectedStructureKind::Static(i) => {
                                    if let Some(s) = this.project.static_structures.get_mut(i) {
                                        s.tick_interval_ms = clamped;
                                    }
                                }
                                SelectedStructureKind::Procedural(i) => {
                                    if let Some(p) = this.project.procedural_structures.get_mut(i) {
                                        p.tick_interval_ms = clamped;
                                    }
                                }
                            }
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(&script_filter_input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&script_name_input, |this, state, event: &InputEvent, cx| {
                if this.suppress_script_editor_sync {
                    return;
                }
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    match this.script_editor_mode {
                        ScriptEditorMode::Wasm => {
                            if let Some(script) =
                                this.project.scripts.get_mut(this.selected_script_index)
                            {
                                if script.name != val {
                                    script.name = val;
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            }
                        }
                        ScriptEditorMode::WorldgenSlang => {
                            if let Some(script) = this
                                .project
                                .worldgen_scripts
                                .get_mut(this.selected_worldgen_script_index)
                            {
                                if script.name != val {
                                    script.name = val;
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            }
                        }
                    }
                }
            }),
            cx.subscribe(&script_code_editor, |this, state, event: &InputEvent, cx| {
                if this.suppress_script_editor_sync {
                    return;
                }
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().to_string();
                    match this.script_editor_mode {
                        ScriptEditorMode::Wasm => {
                            if let Some(script) =
                                this.project.scripts.get_mut(this.selected_script_index)
                            {
                                if script.source != val {
                                    script.source = val;
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            }
                        }
                        ScriptEditorMode::WorldgenSlang => {
                            if let Some(script) = this
                                .project
                                .worldgen_scripts
                                .get_mut(this.selected_worldgen_script_index)
                            {
                                if script.source != val {
                                    script.source = val;
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            }
                        }
                    }
                }
            }),
            cx.subscribe(&biome_generator_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let val = state.read(cx).value().trim().to_string();
                    if let Some(bio) = this.project.biomes.get_mut(this.selected_biome_index) {
                        let next = if val.is_empty() { None } else { Some(val) };
                        if bio.generator != next {
                            bio.generator = next;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                }
            }),
            cx.subscribe(
                &manifest_wg_pipeline_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().trim().to_string();
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        let next = if val.is_empty() { None } else { Some(val) };
                        if wg.pipeline != next {
                            wg.pipeline = next;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &manifest_wg_default_gen_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().trim().to_string();
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        let next = if val.is_empty() { None } else { Some(val) };
                        if wg.default_biome_generator != next {
                            wg.default_biome_generator = next;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
        ];

        let mut app = Self {
            project,
            saved_blocks,
            saved_biomes,
            saved_static_structures,
            saved_procedural_structures,
            saved_scripts,
            active_tab: StudioTab::Blocks,
            selected_block_index: 0,
            selected_biome_index: 0,
            selected_structure_index: 0,
            selected_structure: SelectedStructureKind::Static(0),
            selected_script_index: 0,
            script_compiling: false,
            suppress_script_editor_sync: false,
            wasm_simulator: StudioWasmSimulator::new().ok(),
            sim_canvas: None,
            gameplay_mode: false,
            gameplay_snapshot: None,
            gameplay_right_press_pos: None,
            sim_tick_playing: false,
            sim_tick_period_ms: 500,
            sim_tick_count: 0,
            sim_tick_generation: 0,
            sim_seed: 1337,
            sim_event_logs: Vec::new(),
            root_focus_handle,
            status_message,
            validation_issues,
            gl_renderer,
            block_camera: OrbitCamera::for_block(),
            structure_camera: OrbitCamera::for_structure(initial_struct_size),
            biome_chunk_camera: OrbitCamera::for_biome_chunk_128(),
            block_viewport_cache: ViewportImageCache::default(),
            structure_viewport_cache: ViewportImageCache::default(),
            biome_chunk_cache: ViewportImageCache::default(),
            noise_2d_cache: ViewportImageCache::default(),
            noise_cross_cache: ViewportImageCache::default(),
            texture_thumbnails: BTreeMap::new(),
            block_icons: BTreeMap::new(),
            structure_thumbnails: BTreeMap::new(),
            thumbnails_dirty: true,
            block_preview_dirty: true,
            structure_preview_dirty: true,
            noise_dirty: true,
            biome_chunk_mesh_dirty: true,
            biome_chunk_render_dirty: true,
            noise_params,
            last_noise_stats: None,
            active_tool: VoxelTool::Attach,
            brush_block: initial_brush,
            mirror_x: false,
            mirror_z: false,
            active_slice_y: None,
            hover_hit: None,
            box_start: None,
            structure_history: StructureHistory::default(),
            drag_mode: DragMode::None,
            last_pointer_pos: None,
            structure_viewport_bounds: Bounds::default(),
            active_texture_slot: 0,
            manifest_id_input,
            manifest_name_input,
            manifest_version_input,
            manifest_wg_pipeline_input,
            manifest_wg_default_gen_input,
            block_name_input,
            block_filter_input,
            texture_filter_input,
            block_inset_input,
            mesh_select,
            emission_color_picker,
            biome_name_input,
            biome_filter_input,
            biome_temp_input,
            biome_hum_input,
            biome_base_height_input,
            biome_sub_depth_input,
            biome_generator_input,
            biome_custom_param_inputs: Vec::new(),
            noise_seed_input,
            noise_cam_x_input,
            noise_cam_z_input,
            noise_scale_input,
            biome_layer_inputs: Vec::new(),
            biome_spawn_inputs: Vec::new(),
            biome_dynamic_subscriptions: Vec::new(),
            structure_name_input,
            structure_block_filter_input,
            struct_size_x_input,
            struct_size_y_input,
            struct_size_z_input,
            struct_anchor_x_input,
            struct_anchor_y_input,
            struct_anchor_z_input,
            sim_tick_period_input,
            proc_palette_key_input,
            proc_palette_block_input,
            proc_param_key_input,
            proc_param_value_input,
            script_filter_input,
            script_name_input,
            script_code_editor,
            script_editor_mode: ScriptEditorMode::Wasm,
            selected_worldgen_script_index: 0,
            saved_worldgen_scripts,
            worldgen_validating: false,
            _subscriptions: subscriptions,
        };
        app.sync_inputs(window, cx);
        app.sync_biome_dynamic_inputs(window, cx);
        app.sync_script_editor(window, cx);
        app
    }

    pub fn sync_script_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suppress_script_editor_sync = true;
        match self.script_editor_mode {
            ScriptEditorMode::Wasm => {
                if let Some(script) = self.project.scripts.get(self.selected_script_index).cloned() {
                    self.script_name_input.update(cx, |input, cx| {
                        input.set_value(script.name.clone(), window, cx);
                    });
                    self.script_code_editor.update(cx, |editor, cx| {
                        editor.set_highlighter(script.language.tree_sitter_name(), cx);
                        editor.set_value(script.source.clone(), window, cx);
                    });
                } else {
                    self.script_name_input.update(cx, |input, cx| {
                        input.set_value(String::new(), window, cx);
                    });
                    self.script_code_editor.update(cx, |editor, cx| {
                        editor.set_value(String::new(), window, cx);
                    });
                }
            }
            ScriptEditorMode::WorldgenSlang => {
                if let Some(script) = self
                    .project
                    .worldgen_scripts
                    .get(self.selected_worldgen_script_index)
                    .cloned()
                {
                    self.script_name_input.update(cx, |input, cx| {
                        input.set_value(script.name.clone(), window, cx);
                    });
                    self.script_code_editor.update(cx, |editor, cx| {
                        editor.set_highlighter("c", cx);
                        editor.set_value(script.source.clone(), window, cx);
                    });
                } else {
                    self.script_name_input.update(cx, |input, cx| {
                        input.set_value(String::new(), window, cx);
                    });
                    self.script_code_editor.update(cx, |editor, cx| {
                        editor.set_value(String::new(), window, cx);
                    });
                }
            }
        }
        self.suppress_script_editor_sync = false;
    }

    pub fn set_script_editor_mode(
        &mut self,
        mode: ScriptEditorMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.script_editor_mode != mode {
            self.script_editor_mode = mode;
            self.sync_script_editor(window, cx);
            cx.notify();
        }
    }

    pub fn add_new_worldgen_script(
        &mut self,
        is_pipeline: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefix = if is_pipeline { "pipeline" } else { "biome_gen" };
        let mut suffix = self.project.worldgen_scripts.len() + 1;
        let name = loop {
            let candidate = format!("{}_{}", prefix, suffix);
            if !self
                .project
                .worldgen_scripts
                .iter()
                .any(|s| s.name == candidate)
            {
                break candidate;
            }
            suffix += 1;
        };
        let struct_name = if is_pipeline {
            format!("CustomWorldPipeline{}", suffix)
        } else {
            format!("CustomBiomeGen{}", suffix)
        };
        let source = if is_pipeline {
            slang_world_pipeline_template(&struct_name)
        } else {
            slang_biome_generator_template(&struct_name)
        };
        self.project.worldgen_scripts.push(WorldgenScriptAsset {
            name: name.clone(),
            source,
            last_validate_log: String::new(),
            last_validate_ok: None,
        });
        self.script_editor_mode = ScriptEditorMode::WorldgenSlang;
        self.selected_worldgen_script_index = self.project.worldgen_scripts.len().saturating_sub(1);
        self.sync_script_editor(window, cx);
        self.mark_project_dirty();
        self.status_message = format!("Script Slang worldgen '{}' criado", name);
        cx.notify();
    }

    pub fn select_worldgen_script(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < self.project.worldgen_scripts.len() {
            self.script_editor_mode = ScriptEditorMode::WorldgenSlang;
            self.selected_worldgen_script_index = index;
            self.sync_script_editor(window, cx);
            cx.notify();
        }
    }

    pub fn duplicate_selected_worldgen_script(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self
            .project
            .worldgen_scripts
            .get(self.selected_worldgen_script_index)
            .cloned()
        else {
            return;
        };
        let mut suffix = 2usize;
        let new_name = loop {
            let candidate = format!("{}_{}", current.name, suffix);
            if !self
                .project
                .worldgen_scripts
                .iter()
                .any(|s| s.name == candidate)
            {
                break candidate;
            }
            suffix += 1;
        };
        self.project.worldgen_scripts.push(WorldgenScriptAsset {
            name: new_name.clone(),
            source: current.source,
            last_validate_log: String::new(),
            last_validate_ok: None,
        });
        self.selected_worldgen_script_index = self.project.worldgen_scripts.len().saturating_sub(1);
        self.sync_script_editor(window, cx);
        self.mark_project_dirty();
        self.status_message = format!("Script Slang '{}' duplicado", new_name);
        cx.notify();
    }

    pub fn remove_selected_worldgen_script(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_worldgen_script_index < self.project.worldgen_scripts.len() {
            let removed = self
                .project
                .worldgen_scripts
                .remove(self.selected_worldgen_script_index);
            self.selected_worldgen_script_index = self
                .selected_worldgen_script_index
                .min(self.project.worldgen_scripts.len().saturating_sub(1));
            self.sync_script_editor(window, cx);
            self.mark_project_dirty();
            self.status_message = format!("Script Slang '{}' removido", removed.name);
            cx.notify();
        }
    }

    pub fn reset_selected_worldgen_template(
        &mut self,
        is_pipeline: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(script) = self
            .project
            .worldgen_scripts
            .get_mut(self.selected_worldgen_script_index)
        {
            let pascal: String = script
                .name
                .split('_')
                .filter(|p| !p.is_empty())
                .map(|part| {
                    let mut chars = part.chars();
                    match chars.next() {
                        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                        None => String::new(),
                    }
                })
                .collect();
            let struct_name = if pascal.is_empty() {
                if is_pipeline {
                    "CustomWorldPipeline".to_string()
                } else {
                    "CustomBiomeGen".to_string()
                }
            } else {
                pascal
            };
            script.source = if is_pipeline {
                slang_world_pipeline_template(&struct_name)
            } else {
                slang_biome_generator_template(&struct_name)
            };
            script.last_validate_ok = None;
            self.sync_script_editor(window, cx);
            self.mark_project_dirty();
            cx.notify();
        }
    }

    pub fn validate_selected_worldgen_slang(&mut self, cx: &mut Context<Self>) {
        if self.worldgen_validating {
            return;
        }
        self.worldgen_validating = true;
        let result = validate_worldgen_slang(&self.project);
        self.worldgen_validating = false;
        if let Some(script) = self
            .project
            .worldgen_scripts
            .get_mut(self.selected_worldgen_script_index)
        {
            script.last_validate_ok = Some(result.success);
            script.last_validate_log = result.log.clone();
        }
        self.status_message = if result.success {
            format!(
                "Slang worldgen validado ({} geradores, {} pipelines)",
                result.detected_generators.len(),
                result.detected_pipelines.len()
            )
        } else {
            "Erro ao validar Slang worldgen (veja o console)".to_string()
        };
        cx.notify();
    }

    pub fn save_worldgen_scripts_edits(&mut self, cx: &mut Context<Self>) {
        self.saved_worldgen_scripts = self.project.worldgen_scripts.clone();
        self.persist_if_backed("Scripts Slang worldgen salvos");
        cx.notify();
    }

    pub fn discard_worldgen_scripts_edits(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project.worldgen_scripts = self.saved_worldgen_scripts.clone();
        self.selected_worldgen_script_index = self
            .selected_worldgen_script_index
            .min(self.project.worldgen_scripts.len().saturating_sub(1));
        self.sync_script_editor(window, cx);
        self.revalidate();
        self.status_message = "Edicoes de scripts Slang worldgen descartadas".to_string();
        cx.notify();
    }

    pub fn open_worldgen_script_for_generator(
        &mut self,
        generator_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let short = generator_name
            .rsplit_once(':')
            .map(|(_, s)| s)
            .unwrap_or(generator_name)
            .trim();
        if let Some(idx) = self.project.worldgen_scripts.iter().position(|script| {
            let (gens, pipes) = extract_slang_implementations(&script.source);
            gens.iter().any(|g| g == short) || pipes.iter().any(|p| p == short)
        }) {
            self.script_editor_mode = ScriptEditorMode::WorldgenSlang;
            self.selected_worldgen_script_index = idx;
            self.active_tab = StudioTab::Scripts;
            self.sync_script_editor(window, cx);
            self.status_message = format!("Script Slang de '{}' aberto", generator_name);
            cx.notify();
        }
    }

    pub fn add_new_script(
        &mut self,
        language: ScriptLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut suffix = self.project.scripts.len() + 1;
        let name = loop {
            let candidate = format!("script_{}", suffix);
            if !self.project.scripts.iter().any(|s| s.name == candidate) {
                break candidate;
            }
            suffix += 1;
        };
        let source = starter_template(language, &name);
        self.project.scripts.push(ScriptAsset {
            name: name.clone(),
            language,
            source,
            wasm_bytes: None,
            last_compile_log: String::new(),
            last_compile_ok: None,
        });
        self.selected_script_index = self.project.scripts.len().saturating_sub(1);
        self.sync_script_editor(window, cx);
        self.mark_project_dirty();
        self.status_message = format!("Script '{}' ({}) criado", name, language.badge());
        cx.notify();
    }

    pub fn select_script(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < self.project.scripts.len() {
            self.selected_script_index = index;
            self.sync_script_editor(window, cx);
            cx.notify();
        }
    }

    pub fn duplicate_selected_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut cloned) = self.project.scripts.get(self.selected_script_index).cloned() else {
            return;
        };
        let mut suffix = 2usize;
        let new_name = loop {
            let candidate = format!("{}_{}", cloned.name, suffix);
            if !self.project.scripts.iter().any(|s| s.name == candidate) {
                break candidate;
            }
            suffix += 1;
        };
        cloned.name = new_name.clone();
        self.project.scripts.push(cloned);
        self.selected_script_index = self.project.scripts.len().saturating_sub(1);
        self.sync_script_editor(window, cx);
        self.mark_project_dirty();
        self.status_message = format!("Script duplicado como '{}'", new_name);
        cx.notify();
    }

    pub fn remove_selected_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_script_index < self.project.scripts.len() {
            let removed = self.project.scripts.remove(self.selected_script_index);
            self.selected_script_index = self
                .selected_script_index
                .min(self.project.scripts.len().saturating_sub(1));
            self.sync_script_editor(window, cx);
            self.mark_project_dirty();
            self.status_message = format!("Script '{}' removido", removed.name);
            cx.notify();
        }
    }

    pub fn set_selected_script_language(
        &mut self,
        language: ScriptLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(script) = self.project.scripts.get_mut(self.selected_script_index) else {
            return;
        };
        if script.language == language {
            return;
        }
        let previous_template = starter_template(script.language, &script.name);
        script.language = language;
        if script.source.trim().is_empty() || script.source == previous_template {
            script.source = starter_template(language, &script.name);
        }
        self.sync_script_editor(window, cx);
        self.mark_project_dirty();
        self.status_message = format!("Linguagem alterada para {}", language.badge());
        cx.notify();
    }

    pub fn reset_selected_script_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let badge = {
            let Some(script) = self.project.scripts.get_mut(self.selected_script_index) else {
                return;
            };
            script.source = starter_template(script.language, &script.name);
            script.language.badge()
        };
        self.sync_script_editor(window, cx);
        self.mark_project_dirty();
        self.status_message = format!("Template {} inserido", badge);
        cx.notify();
    }

    pub fn compile_selected_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.script_compiling {
            return;
        }
        let Some(script) = self.project.scripts.get(self.selected_script_index).cloned() else {
            return;
        };
        let target_index = self.selected_script_index;
        self.script_compiling = true;
        self.status_message = format!(
            "Compilando '{}' ({}) para .wasm...",
            script.name,
            script.language.badge()
        );
        cx.notify();

        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let compile_result = background
                .spawn(async move {
                    compile_script_to_wasm(script.language, &script.name, &script.source)
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.script_compiling = false;
                if let Some(target) = this.project.scripts.get_mut(target_index) {
                    target.last_compile_log = compile_result.log.clone();
                    target.last_compile_ok = Some(compile_result.success);
                    if let Some(bytes) = compile_result.wasm_bytes {
                        let byte_count = bytes.len();
                        target.wasm_bytes = Some(bytes);
                        this.status_message = format!(
                            "Script '{}' compilado ({} bytes .wasm)",
                            target.name, byte_count
                        );
                        this.mark_project_dirty();
                    } else {
                        this.status_message =
                            format!("Falha ao compilar '{}'", target.name);
                        this.revalidate();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_script_edits(&mut self, cx: &mut Context<Self>) {
        self.saved_scripts = self.project.scripts.clone();
        self.saved_procedural_structures = self.project.procedural_structures.clone();
        self.persist_if_backed("Edicoes de scripts salvas");
        cx.notify();
    }

    pub fn discard_script_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project.scripts = self.saved_scripts.clone();
        self.project.procedural_structures = self.saved_procedural_structures.clone();
        self.selected_script_index = self
            .selected_script_index
            .min(self.project.scripts.len().saturating_sub(1));
        self.sync_script_editor(window, cx);
        self.revalidate();
        self.status_message = "Edicoes de scripts descartadas".to_string();
        cx.notify();
    }

    pub fn find_script_index_by_handler(&self, handler: &str) -> Option<usize> {
        let stripped = handler
            .strip_prefix(&format!("{}:", self.project.manifest.id))
            .unwrap_or(handler);
        self.project
            .scripts
            .iter()
            .position(|script| script.name == stripped || script.name == handler)
    }

    pub fn active_structure_canvas(&self) -> Option<&StaticStructureAsset> {
        if let Some(canvas) = self.sim_canvas.as_ref() {
            return Some(canvas);
        }
        match self.selected_structure {
            SelectedStructureKind::Static(idx) => self.project.static_structures.get(idx),
            SelectedStructureKind::Procedural(_) => None,
        }
    }

    pub fn ensure_sim_canvas(&mut self) -> Option<&mut StaticStructureAsset> {
        if self.sim_canvas.is_none() {
            self.sim_canvas = match self.selected_structure {
                SelectedStructureKind::Static(idx) => {
                    self.project.static_structures.get(idx).cloned()
                }
                SelectedStructureKind::Procedural(idx) => {
                    self.project.procedural_structures.get(idx).map(|proc_struct| {
                        let mut canvas = StaticStructureAsset::default_new(
                            proc_struct.name.clone(),
                            proc_struct.max_extents,
                        );
                        canvas.anchor_offset = proc_struct.anchor_offset;
                        canvas.handler = Some(proc_struct.handler.clone());
                        canvas
                    })
                }
            };
        }
        self.sim_canvas.as_mut()
    }

    pub fn push_sim_log(&mut self, message: impl Into<String>) {
        self.sim_event_logs.push(message.into());
        if self.sim_event_logs.len() > 24 {
            let excess = self.sim_event_logs.len() - 24;
            self.sim_event_logs.drain(0..excess);
        }
    }

    pub fn select_static_structure(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gameplay_mode {
            self.disable_gameplay_mode(cx);
        }
        self.sim_pause_ticks(cx);
        self.sim_canvas = None;
        self.sim_tick_count = 0;
        self.selected_structure_index = idx;
        self.selected_structure = SelectedStructureKind::Static(idx);
        if let Some(s) = self.project.static_structures.get(idx) {
            self.structure_camera = OrbitCamera::for_structure(s.size);
            let tick_ms = if s.tick_interval_ms > 0 {
                s.tick_interval_ms
            } else {
                500
            };
            self.sim_tick_period_ms = tick_ms;
            self.sim_tick_period_input.update(cx, |input, cx| {
                input.set_value(tick_ms.to_string(), window, cx);
            });
        }
        self.structure_history.clear();
        self.active_slice_y = None;
        self.hover_hit = None;
        self.box_start = None;
        self.structure_preview_dirty = true;
        self.sync_inputs(window, cx);
        cx.notify();
    }

    pub fn select_procedural_structure(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gameplay_mode {
            self.disable_gameplay_mode(cx);
        }
        self.sim_pause_ticks(cx);
        self.sim_tick_count = 0;
        self.selected_structure = SelectedStructureKind::Procedural(idx);
        self.sim_canvas = None;
        if let Some(p) = self.project.procedural_structures.get(idx).cloned() {
            self.structure_camera = OrbitCamera::for_structure(p.max_extents);
            let tick_ms = if p.tick_interval_ms > 0 {
                p.tick_interval_ms
            } else {
                500
            };
            self.sim_tick_period_ms = tick_ms;
            self.sim_tick_period_input.update(cx, |input, cx| {
                input.set_value(tick_ms.to_string(), window, cx);
            });
            self.structure_name_input.update(cx, |input, cx| {
                input.set_value(p.name.clone(), window, cx);
            });
            self.struct_size_x_input.update(cx, |input, cx| {
                input.set_value(p.max_extents[0].to_string(), window, cx);
            });
            self.struct_size_y_input.update(cx, |input, cx| {
                input.set_value(p.max_extents[1].to_string(), window, cx);
            });
            self.struct_size_z_input.update(cx, |input, cx| {
                input.set_value(p.max_extents[2].to_string(), window, cx);
            });
            self.struct_anchor_x_input.update(cx, |input, cx| {
                input.set_value(p.anchor_offset[0].to_string(), window, cx);
            });
            self.struct_anchor_y_input.update(cx, |input, cx| {
                input.set_value(p.anchor_offset[1].to_string(), window, cx);
            });
            self.struct_anchor_z_input.update(cx, |input, cx| {
                input.set_value(p.anchor_offset[2].to_string(), window, cx);
            });
        }
        let _ = self.ensure_sim_canvas();
        self.structure_history.clear();
        self.active_slice_y = None;
        self.hover_hit = None;
        self.box_start = None;
        self.structure_preview_dirty = true;
        cx.notify();
    }

    pub fn add_new_procedural_structure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut suffix = self.project.procedural_structures.len() + 1;
        let name = loop {
            let candidate = format!("dinamica_{}", suffix);
            if !self
                .project
                .procedural_structures
                .iter()
                .any(|p| p.name == candidate)
            {
                break candidate;
            }
            suffix += 1;
        };
        let default_block = self
            .project
            .blocks
            .first()
            .map(|b| format!("{}:{}", self.project.manifest.id, b.name))
            .unwrap_or_else(|| "core:pedra".to_string());
        let created = ProceduralStructureAsset::default_for_script(
            name.clone(),
            String::new(),
            default_block,
        );
        self.project.procedural_structures.push(created);
        let new_idx = self.project.procedural_structures.len() - 1;
        self.mark_project_dirty();
        self.select_procedural_structure(new_idx, window, cx);
        self.status_message = format!("Estrutura dinamica '{}' criada", name);
        cx.notify();
    }

    pub fn remove_selected_structure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gameplay_mode {
            self.disable_gameplay_mode(cx);
        }
        self.sim_pause_ticks(cx);
        match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                if self.project.static_structures.len() > 1
                    && idx < self.project.static_structures.len()
                {
                    self.project.static_structures.remove(idx);
                    let next_idx = idx.min(self.project.static_structures.len().saturating_sub(1));
                    self.mark_project_dirty();
                    self.thumbnails_dirty = true;
                    self.select_static_structure(next_idx, window, cx);
                }
            }
            SelectedStructureKind::Procedural(idx) => {
                if idx < self.project.procedural_structures.len() {
                    self.project.procedural_structures.remove(idx);
                    self.mark_project_dirty();
                    if !self.project.procedural_structures.is_empty() {
                        let next_idx =
                            idx.min(self.project.procedural_structures.len().saturating_sub(1));
                        self.select_procedural_structure(next_idx, window, cx);
                    } else if !self.project.static_structures.is_empty() {
                        self.select_static_structure(0, window, cx);
                    }
                }
            }
        }
    }

    pub fn resolve_selected_structure_wasm(&mut self) -> Result<(Vec<u8>, SimRunContext), String> {
        let table = build_block_table(&self.project);
        let mut local_voxels = HashMap::new();
        if let Some(canvas) = self.active_structure_canvas() {
            for y in 0..canvas.size[1] as i32 {
                for z in 0..canvas.size[2] as i32 {
                    for x in 0..canvas.size[0] as i32 {
                        if let Some(block_name) = canvas.get(x, y, z) {
                            let block_id = table.id_for_name(block_name);
                            if block_id != 0 {
                                local_voxels.insert([x, y, z], block_id);
                            }
                        }
                    }
                }
            }
        }
        let block_ids = table.entries().clone();
        let (handler_opt, context) = match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                let structure = self
                    .project
                    .static_structures
                    .get(idx)
                    .ok_or_else(|| "Nenhuma estrutura estatica selecionada".to_string())?;
                let mut palette = HashMap::new();
                if let Some(first_block) = self.project.blocks.first() {
                    palette.insert("main".to_string(), table.id_for_name(&first_block.name));
                }
                for block in &self.project.blocks {
                    palette.insert(block.name.clone(), table.id_for_name(&block.name));
                }
                let ctx = SimRunContext {
                    anchor: [
                        -structure.anchor_offset[0],
                        -structure.anchor_offset[1],
                        -structure.anchor_offset[2],
                    ],
                    anchor_offset: structure.anchor_offset,
                    rotation_yaw: 0,
                    seed: self.sim_seed,
                    palette,
                    params: HashMap::new(),
                    local_voxels,
                    block_ids,
                };
                (structure.handler.clone(), ctx)
            }
            SelectedStructureKind::Procedural(idx) => {
                let structure = self
                    .project
                    .procedural_structures
                    .get(idx)
                    .ok_or_else(|| "Nenhuma estrutura dinamica selecionada".to_string())?;
                let mut palette = HashMap::new();
                for block in &self.project.blocks {
                    palette.insert(block.name.clone(), table.id_for_name(&block.name));
                }
                for (key, block_name) in &structure.palette {
                    let block_id = table.id_for_name(block_name);
                    if block_id != 0 {
                        palette.insert(key.clone(), block_id);
                    }
                }
                let params: HashMap<String, f32> = structure
                    .params
                    .iter()
                    .map(|(k, &v)| (k.clone(), v))
                    .collect();
                let ctx = SimRunContext {
                    anchor: [
                        (structure.max_extents[0] as i32) / 2,
                        0,
                        (structure.max_extents[2] as i32) / 2,
                    ],
                    anchor_offset: structure.anchor_offset,
                    rotation_yaw: 0,
                    seed: self.sim_seed,
                    palette,
                    params,
                    local_voxels,
                    block_ids,
                };
                let handler = if structure.handler.trim().is_empty() {
                    None
                } else {
                    Some(structure.handler.clone())
                };
                (handler, ctx)
            }
        };

        let handler_name = handler_opt
            .ok_or_else(|| "Estrutura nao possui script Wasm associado".to_string())?;
        let script_idx = self
            .find_script_index_by_handler(&handler_name)
            .ok_or_else(|| format!("Script '{}' nao encontrado no projeto", handler_name))?;

        if self.project.scripts[script_idx].wasm_bytes.is_none() {
            let script = self.project.scripts[script_idx].clone();
            if script.source.trim().is_empty() {
                return Err(format!("Script '{}' sem codigo fonte nem .wasm", script.name));
            }
            let compiled = compile_script_to_wasm(script.language, &script.name, &script.source);
            self.project.scripts[script_idx].last_compile_log = compiled.log.clone();
            self.project.scripts[script_idx].last_compile_ok = Some(compiled.success);
            if let Some(bytes) = compiled.wasm_bytes {
                self.project.scripts[script_idx].wasm_bytes = Some(bytes);
            } else {
                return Err(format!("Falha ao compilar '{}': {}", script.name, compiled.log));
            }
        }

        let wasm_bytes = self.project.scripts[script_idx]
            .wasm_bytes
            .clone()
            .ok_or_else(|| "Binario .wasm indisponivel".to_string())?;
        Ok((wasm_bytes, context))
    }

    pub fn trigger_sim_on_generate(&mut self, cx: &mut Context<Self>) {
        let (wasm_bytes, context) = match self.resolve_selected_structure_wasm() {
            Ok(pair) => pair,
            Err(err) => {
                self.push_sim_log(format!("on_generate: {}", err));
                self.status_message = err;
                cx.notify();
                return;
            }
        };
        let Some(simulator) = self.wasm_simulator.as_ref() else {
            self.push_sim_log("Simulador Wasm indisponivel");
            cx.notify();
            return;
        };
        match simulator.run_generate(&wasm_bytes, context) {
            Ok(output) => {
                let table = build_block_table(&self.project);
                let placed = if let Some(canvas) = self.ensure_sim_canvas() {
                    canvas.voxels.fill(None);
                    apply_emitted_to_canvas(canvas, &output.emitted_voxels, &table)
                } else {
                    0
                };
                for log in output.logs {
                    self.push_sim_log(log);
                }
                self.push_sim_log(format!(
                    "on_generate (seed={}): {} voxels gerados ({} dentro da grade)",
                    self.sim_seed,
                    output.emitted_voxels.len(),
                    placed
                ));
                self.status_message = format!("on_generate: {} voxels", placed);
                self.structure_preview_dirty = true;
            }
            Err(err) => {
                self.push_sim_log(format!("on_generate ERRO: {}", err));
                self.status_message = format!("Erro on_generate: {}", err);
            }
        }
        cx.notify();
    }

    pub fn trigger_sim_on_load(&mut self, cx: &mut Context<Self>) {
        let (wasm_bytes, context) = match self.resolve_selected_structure_wasm() {
            Ok(pair) => pair,
            Err(err) => {
                self.push_sim_log(format!("on_load: {}", err));
                self.status_message = err;
                cx.notify();
                return;
            }
        };
        let anchor = context.anchor;
        let _ = self.ensure_sim_canvas();
        let Some(simulator) = self.wasm_simulator.as_ref() else {
            return;
        };
        match simulator.run_event(&wasm_bytes, context, SIM_EVENT_SPAWNED, anchor, 0, 0) {
            Ok(output) => {
                let table = build_block_table(&self.project);
                let applied = if let Some(canvas) = self.sim_canvas.as_mut() {
                    apply_mutations_to_canvas(canvas, &output.world_mutations, &table)
                } else {
                    0
                };
                for log in output.logs {
                    self.push_sim_log(log);
                }
                if let Some(delay_ms) = output.scheduled_tick_delay_ms {
                    self.push_sim_log(format!("on_load: agendou tick em {} ms", delay_ms));
                }
                self.push_sim_log(format!("on_load: {} mutacao(oes) aplicadas", applied));
                self.status_message = format!("on_load executado ({} mutacoes)", applied);
                self.structure_preview_dirty = true;
            }
            Err(err) => {
                self.push_sim_log(format!("on_load ERRO: {}", err));
                self.status_message = format!("Erro on_load: {}", err);
            }
        }
        cx.notify();
    }

    pub fn trigger_sim_tick_once(&mut self, cx: &mut Context<Self>) {
        let (wasm_bytes, context) = match self.resolve_selected_structure_wasm() {
            Ok(pair) => pair,
            Err(err) => {
                self.sim_tick_playing = false;
                self.sim_tick_generation += 1;
                self.push_sim_log(format!("on_tick: {}", err));
                self.status_message = err;
                cx.notify();
                return;
            }
        };
        let anchor = context.anchor;
        let _ = self.ensure_sim_canvas();
        let Some(simulator) = self.wasm_simulator.as_ref() else {
            return;
        };
        match simulator.run_event(&wasm_bytes, context, SIM_EVENT_TICK, anchor, 0, 0) {
            Ok(output) => {
                let table = build_block_table(&self.project);
                let applied = if let Some(canvas) = self.sim_canvas.as_mut() {
                    apply_mutations_to_canvas(canvas, &output.world_mutations, &table)
                } else {
                    0
                };
                self.sim_tick_count += 1;
                for log in output.logs {
                    self.push_sim_log(log);
                }
                if applied > 0 {
                    self.push_sim_log(format!(
                        "tick #{}: {} mutacao(oes)",
                        self.sim_tick_count, applied
                    ));
                    self.structure_preview_dirty = true;
                }
            }
            Err(err) => {
                self.sim_tick_playing = false;
                self.sim_tick_generation += 1;
                self.push_sim_log(format!("on_tick ERRO: {}", err));
                self.status_message = format!("Erro on_tick: {}", err);
            }
        }
        cx.notify();
    }

    pub fn sim_play_ticks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sim_tick_playing {
            return;
        }
        self.sim_tick_generation += 1;
        let my_generation = self.sim_tick_generation;
        self.sim_tick_playing = true;
        self.push_sim_log(format!(
            "Ticks iniciados (periodo={} ms)",
            self.sim_tick_period_ms
        ));
        cx.notify();

        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let period_ms = this
                    .read_with(cx, |this, _| {
                        if this.sim_tick_playing && this.sim_tick_generation == my_generation {
                            Some(this.sim_tick_period_ms.max(50) as u64)
                        } else {
                            None
                        }
                    })
                    .ok()
                    .flatten();
                let Some(wait_ms) = period_ms else {
                    break;
                };
                background.timer(Duration::from_millis(wait_ms)).await;
                let still_running = this
                    .update_in(cx, |this, _, cx| {
                        if !this.sim_tick_playing || this.sim_tick_generation != my_generation {
                            return false;
                        }
                        this.trigger_sim_tick_once(cx);
                        this.sim_tick_playing && this.sim_tick_generation == my_generation
                    })
                    .unwrap_or(false);
                if !still_running {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn sim_pause_ticks(&mut self, cx: &mut Context<Self>) {
        if self.sim_tick_playing {
            self.sim_tick_playing = false;
            self.sim_tick_generation += 1;
            self.push_sim_log("Ticks pausados");
            cx.notify();
        }
    }

    pub fn sim_stop_restart(&mut self, cx: &mut Context<Self>) {
        self.sim_tick_playing = false;
        self.sim_tick_generation += 1;
        self.sim_tick_count = 0;
        if self.gameplay_mode {
            if let Some(snapshot) = self.gameplay_snapshot.clone() {
                self.sim_canvas = Some(snapshot);
            }
        } else {
            match self.selected_structure {
                SelectedStructureKind::Static(_) => {
                    self.sim_canvas = None;
                }
                SelectedStructureKind::Procedural(_) => {
                    self.sim_canvas = None;
                    let _ = self.ensure_sim_canvas();
                }
            }
        }
        self.push_sim_log("Simulacao reiniciada");
        self.status_message = "Simulacao reiniciada".to_string();
        self.structure_preview_dirty = true;
        cx.notify();
    }

    pub fn toggle_gameplay_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gameplay_mode {
            self.disable_gameplay_mode(cx);
        } else {
            let _ = self.ensure_sim_canvas();
            self.gameplay_snapshot = self.sim_canvas.clone();
            self.gameplay_mode = true;
            self.gameplay_right_press_pos = None;
            if self.brush_block.is_none() {
                self.brush_block = self.project.blocks.first().map(|b| b.name.clone());
            }
            self.root_focus_handle.focus(window, cx);
            self.push_sim_log("Modo Gameplay ativado (ESC para sair e restaurar)");
            self.status_message = "Modo Gameplay ativo (ESC para sair)".to_string();
            self.structure_preview_dirty = true;
            cx.notify();
        }
    }

    pub fn disable_gameplay_mode(&mut self, cx: &mut Context<Self>) {
        if !self.gameplay_mode {
            return;
        }
        self.sim_tick_playing = false;
        self.sim_tick_generation += 1;
        let restored = self.gameplay_snapshot.take();
        match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                if let (Some(snap), Some(orig)) =
                    (restored.as_ref(), self.project.static_structures.get(idx))
                {
                    if snap.voxels == orig.voxels && snap.size == orig.size {
                        self.sim_canvas = None;
                    } else {
                        self.sim_canvas = restored;
                    }
                } else {
                    self.sim_canvas = None;
                }
            }
            SelectedStructureKind::Procedural(_) => {
                self.sim_canvas = restored;
            }
        }
        self.gameplay_mode = false;
        self.gameplay_right_press_pos = None;
        self.push_sim_log("Modo Gameplay encerrado — estrutura restaurada");
        self.status_message = "Modo Gameplay desabilitado (estrutura restaurada)".to_string();
        self.structure_preview_dirty = true;
        cx.notify();
    }

    pub fn gameplay_cycle_brush(&mut self, delta_steps: i32, cx: &mut Context<Self>) {
        if self.project.blocks.is_empty() {
            return;
        }
        let len = self.project.blocks.len() as i32;
        let current_idx = self
            .brush_block
            .as_deref()
            .and_then(|name| self.project.blocks.iter().position(|b| b.name == name))
            .unwrap_or(0) as i32;
        let next_idx = (current_idx + delta_steps).rem_euclid(len) as usize;
        let next_name = self.project.blocks[next_idx].name.clone();
        self.brush_block = Some(next_name.clone());
        self.status_message = format!("Gameplay — bloco selecionado: {}", next_name);
        cx.notify();
    }

    pub fn gameplay_remove_voxel(&mut self, coord: [i32; 3], cx: &mut Context<Self>) {
        let table = build_block_table(&self.project);
        let old_block_id = {
            let Some(canvas) = self.ensure_sim_canvas() else {
                return;
            };
            let Some(old_name) = canvas.get(coord[0], coord[1], coord[2]).map(str::to_owned) else {
                return;
            };
            canvas.set(coord[0], coord[1], coord[2], None);
            table.id_for_name(&old_name)
        };
        self.push_sim_log(format!(
            "on_broken [{}, {}, {}] (id={})",
            coord[0], coord[1], coord[2], old_block_id
        ));
        if let Ok((wasm_bytes, context)) = self.resolve_selected_structure_wasm() {
            if let Some(simulator) = self.wasm_simulator.as_ref() {
                match simulator.run_event(
                    &wasm_bytes,
                    context,
                    SIM_EVENT_VOXEL_BROKEN,
                    coord,
                    old_block_id,
                    0,
                ) {
                    Ok(output) => {
                        if let Some(canvas) = self.sim_canvas.as_mut() {
                            apply_mutations_to_canvas(canvas, &output.world_mutations, &table);
                        }
                        for log in output.logs {
                            self.push_sim_log(log);
                        }
                    }
                    Err(err) => self.push_sim_log(format!("on_broken ERRO: {}", err)),
                }
            }
        }
        self.structure_preview_dirty = true;
        cx.notify();
    }

    pub fn gameplay_place_voxel(&mut self, mut coord: [i32; 3], cx: &mut Context<Self>) {
        let brush_name = match self.brush_block.clone() {
            Some(name) => name,
            None => match self.project.blocks.first() {
                Some(first) => {
                    self.brush_block = Some(first.name.clone());
                    first.name.clone()
                }
                None => return,
            },
        };
        let table = build_block_table(&self.project);
        let new_block_id = table.id_for_name(&brush_name);
        let old_block_id = {
            let Some(canvas) = self.ensure_sim_canvas() else {
                return;
            };
            if coord[1] < 0 {
                return;
            }
            let shift_x = if coord[0] < 0 { (-coord[0]) as u32 } else { 0 };
            let shift_z = if coord[2] < 0 { (-coord[2]) as u32 } else { 0 };
            if shift_x > 0 || shift_z > 0 {
                let next_x = canvas.size[0].saturating_add(shift_x);
                let next_z = canvas.size[2].saturating_add(shift_z);
                if next_x > vox_vpack::MAX_STRUCTURE_EXTENT_XZ
                    || next_z > vox_vpack::MAX_STRUCTURE_EXTENT_XZ
                {
                    return;
                }
                let old_size = canvas.size;
                let old_voxels = canvas.voxels.clone();
                canvas.size = [next_x, old_size[1], next_z];
                canvas.voxels =
                    vec![None; (next_x as usize) * (old_size[1] as usize) * (next_z as usize)];
                for y in 0..old_size[1] {
                    for z in 0..old_size[2] {
                        for x in 0..old_size[0] {
                            let old_idx = ((y as usize) * (old_size[2] as usize) + (z as usize))
                                * (old_size[0] as usize)
                                + (x as usize);
                            if let Some(block) = old_voxels[old_idx].clone() {
                                canvas.set(
                                    (x + shift_x) as i32,
                                    y as i32,
                                    (z + shift_z) as i32,
                                    Some(block),
                                );
                            }
                        }
                    }
                }
                canvas.anchor_offset[0] -= shift_x as i32;
                canvas.anchor_offset[2] -= shift_z as i32;
                coord[0] += shift_x as i32;
                coord[2] += shift_z as i32;
            }
            let needed_x = (coord[0] as u32 + 1).max(canvas.size[0]);
            let needed_y = (coord[1] as u32 + 1).max(canvas.size[1]);
            let needed_z = (coord[2] as u32 + 1).max(canvas.size[2]);
            if needed_x > vox_vpack::MAX_STRUCTURE_EXTENT_XZ
                || needed_y > vox_vpack::MAX_STRUCTURE_EXTENT_Y
                || needed_z > vox_vpack::MAX_STRUCTURE_EXTENT_XZ
            {
                return;
            }
            if needed_x != canvas.size[0]
                || needed_y != canvas.size[1]
                || needed_z != canvas.size[2]
            {
                canvas.resize_preserving_voxels([needed_x, needed_y, needed_z]);
            }
            let prev = canvas
                .get(coord[0], coord[1], coord[2])
                .map(|n| table.id_for_name(n))
                .unwrap_or(0);
            if !canvas.set(coord[0], coord[1], coord[2], Some(brush_name.clone())) {
                return;
            }
            prev
        };
        self.push_sim_log(format!(
            "on_replaced [{}, {}, {}] ({} -> {})",
            coord[0], coord[1], coord[2], old_block_id, brush_name
        ));
        if let Ok((wasm_bytes, context)) = self.resolve_selected_structure_wasm() {
            if let Some(simulator) = self.wasm_simulator.as_ref() {
                match simulator.run_event(
                    &wasm_bytes,
                    context,
                    SIM_EVENT_VOXEL_REPLACED,
                    coord,
                    old_block_id,
                    new_block_id,
                ) {
                    Ok(output) => {
                        if let Some(canvas) = self.sim_canvas.as_mut() {
                            apply_mutations_to_canvas(canvas, &output.world_mutations, &table);
                        }
                        for log in output.logs {
                            self.push_sim_log(log);
                        }
                    }
                    Err(err) => self.push_sim_log(format!("on_replaced ERRO: {}", err)),
                }
            }
        }
        self.structure_preview_dirty = true;
        cx.notify();
    }

    pub fn open_script_for_selected_structure(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handler = match self.selected_structure {
            SelectedStructureKind::Static(idx) => self
                .project
                .static_structures
                .get(idx)
                .and_then(|structure| structure.handler.clone()),
            SelectedStructureKind::Procedural(idx) => self
                .project
                .procedural_structures
                .get(idx)
                .map(|structure| structure.handler.clone())
                .filter(|h| !h.trim().is_empty()),
        };
        let Some(handler_name) = handler else {
            return;
        };
        if let Some(script_index) = self.find_script_index_by_handler(&handler_name) {
            self.selected_script_index = script_index;
            self.sync_script_editor(window, cx);
            self.active_tab = StudioTab::Scripts;
            self.status_message = format!("Script '{}' aberto", handler_name);
            cx.notify();
        }
    }

    pub fn disassociate_script_from_selected_structure(&mut self, cx: &mut Context<Self>) {
        match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                if let Some(structure) = self.project.static_structures.get_mut(idx) {
                    structure.handler = None;
                }
            }
            SelectedStructureKind::Procedural(idx) => {
                if let Some(structure) = self.project.procedural_structures.get_mut(idx) {
                    structure.handler.clear();
                }
            }
        }
        self.mark_project_dirty();
        self.status_message = "Script desassociado da estrutura".to_string();
        cx.notify();
    }

    pub fn associate_script_to_selected_structure(
        &mut self,
        script_name: String,
        cx: &mut Context<Self>,
    ) {
        let canonical = format!("{}:{}", self.project.manifest.id, script_name);
        match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                if let Some(structure) = self.project.static_structures.get_mut(idx) {
                    structure.handler = Some(canonical.clone());
                    if structure.events.is_empty() {
                        structure.events.push("on_broken".to_string());
                    }
                }
            }
            SelectedStructureKind::Procedural(idx) => {
                if let Some(structure) = self.project.procedural_structures.get_mut(idx) {
                    structure.handler = canonical.clone();
                    if structure.events.is_empty() {
                        structure.events.push("on_broken".to_string());
                    }
                }
            }
        }
        self.mark_project_dirty();
        self.status_message = format!("Script '{}' associado a estrutura", canonical);
        cx.notify();
    }

    pub fn create_and_associate_script_for_selected_structure(
        &mut self,
        language: ScriptLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let raw_name = match self.selected_structure {
            SelectedStructureKind::Static(idx) => self
                .project
                .static_structures
                .get(idx)
                .map(|s| {
                    s.handler
                        .as_deref()
                        .and_then(|h| h.rsplit(':').next())
                        .unwrap_or(&s.name)
                        .to_string()
                })
                .unwrap_or_else(|| "estrutura_script".to_string()),
            SelectedStructureKind::Procedural(idx) => self
                .project
                .procedural_structures
                .get(idx)
                .map(|p| {
                    if !p.handler.trim().is_empty() {
                        p.handler
                            .rsplit(':')
                            .next()
                            .unwrap_or(&p.name)
                            .to_string()
                    } else {
                        p.name.clone()
                    }
                })
                .unwrap_or_else(|| "dinamica_script".to_string()),
        };
        let sanitized: String = raw_name
            .to_lowercase()
            .chars()
            .map(|ch| {
                if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        let base_name = if sanitized.is_empty() {
            "estrutura_script".to_string()
        } else {
            sanitized
        };

        let script_name = if !self.project.scripts.iter().any(|s| s.name == base_name) {
            base_name
        } else {
            let mut suffix = 2usize;
            loop {
                let candidate = format!("{}_{}", base_name, suffix);
                if !self.project.scripts.iter().any(|s| s.name == candidate) {
                    break candidate;
                }
                suffix += 1;
            }
        };

        let source = starter_template(language, &script_name);
        self.project.scripts.push(ScriptAsset {
            name: script_name.clone(),
            language,
            source,
            wasm_bytes: None,
            last_compile_log: String::new(),
            last_compile_ok: None,
        });
        let canonical = format!("{}:{}", self.project.manifest.id, script_name);
        match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                if let Some(structure) = self.project.static_structures.get_mut(idx) {
                    structure.handler = Some(canonical.clone());
                    if structure.events.is_empty() {
                        structure.events.push("on_broken".to_string());
                    }
                }
            }
            SelectedStructureKind::Procedural(idx) => {
                if let Some(structure) = self.project.procedural_structures.get_mut(idx) {
                    structure.handler = canonical.clone();
                    if structure.events.is_empty() {
                        structure.events.push("on_broken".to_string());
                    }
                }
            }
        }
        self.selected_script_index = self.project.scripts.len().saturating_sub(1);
        self.active_tab = StudioTab::Scripts;
        self.sync_script_editor(window, cx);
        self.mark_project_dirty();
        self.status_message = format!("Script '{}' criado e associado a estrutura", canonical);
        cx.notify();
    }

    pub fn link_selected_script_to_procedural_structure(&mut self, cx: &mut Context<Self>) {
        let Some(script) = self.project.scripts.get(self.selected_script_index).cloned() else {
            return;
        };
        let canonical_handler = format!("{}:{}", self.project.manifest.id, script.name);
        if self
            .project
            .procedural_structures
            .iter()
            .any(|s| s.handler == canonical_handler || s.handler == script.name)
        {
            self.status_message = format!("Script '{}' ja possui estrutura vinculada", script.name);
            cx.notify();
            return;
        }
        let default_block = self
            .project
            .blocks
            .first()
            .map(|b| format!("{}:{}", self.project.manifest.id, b.name))
            .unwrap_or_else(|| "core:pedra".to_string());
        let structure = ProceduralStructureAsset::default_for_script(
            script.name.clone(),
            canonical_handler,
            default_block,
        );
        self.project.procedural_structures.push(structure);
        self.mark_project_dirty();
        self.status_message = format!(
            "Estrutura procedural '{}' criada e vinculada ao script",
            script.name
        );
        cx.notify();
    }

    pub fn mark_project_dirty(&mut self) {
        self.project.dirty = true;
        self.project.sync_block_order();
        self.revalidate();
    }

    pub fn mark_biome_visuals_dirty(&mut self) {
        self.noise_dirty = true;
        self.biome_chunk_mesh_dirty = true;
        self.biome_chunk_render_dirty = true;
    }

    pub fn revalidate(&mut self) {
        self.validation_issues = validate_project(&self.project);
    }

    pub fn save_blocks_edits(&mut self) {
        self.saved_blocks = self.project.blocks.clone();
        self.persist_if_backed("Edicoes de blocos salvas");
    }

    pub fn discard_blocks_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project.blocks = self.saved_blocks.clone();
        self.selected_block_index = self
            .selected_block_index
            .min(self.project.blocks.len().saturating_sub(1));
        self.active_texture_slot = 0;
        self.block_preview_dirty = true;
        self.thumbnails_dirty = true;
        self.sync_inputs(window, cx);
        self.revalidate();
        self.status_message = "Edicoes de blocos descartadas".to_string();
    }

    pub fn save_biomes_edits(&mut self) {
        self.saved_biomes = self.project.biomes.clone();
        self.persist_if_backed("Edicoes de biomas salvas");
    }

    pub fn discard_biomes_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project.biomes = self.saved_biomes.clone();
        self.selected_biome_index = self
            .selected_biome_index
            .min(self.project.biomes.len().saturating_sub(1));
        self.mark_biome_visuals_dirty();
        self.sync_inputs(window, cx);
        self.sync_biome_dynamic_inputs(window, cx);
        self.sync_script_editor(window, cx);
        self.revalidate();
        self.status_message = "Edicoes de biomas descartadas".to_string();
    }

    pub fn save_structures_edits(&mut self) {
        self.saved_static_structures = self.project.static_structures.clone();
        self.saved_procedural_structures = self.project.procedural_structures.clone();
        self.thumbnails_dirty = true;
        self.persist_if_backed("Edicoes de estruturas salvas");
    }

    pub fn discard_structures_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gameplay_mode {
            self.disable_gameplay_mode(cx);
        }
        self.sim_pause_ticks(cx);
        self.sim_canvas = None;
        self.project.static_structures = self.saved_static_structures.clone();
        self.project.procedural_structures = self.saved_procedural_structures.clone();
        self.selected_structure_index = self
            .selected_structure_index
            .min(self.project.static_structures.len().saturating_sub(1));
        self.selected_structure = SelectedStructureKind::Static(self.selected_structure_index);
        self.structure_history.clear();
        self.hover_hit = None;
        self.box_start = None;
        self.structure_preview_dirty = true;
        self.thumbnails_dirty = true;
        self.sync_inputs(window, cx);
        self.revalidate();
        self.status_message = "Edicoes de estruturas descartadas".to_string();
    }

    fn persist_if_backed(&mut self, base_message: &str) {
        self.project.sync_block_order();
        self.revalidate();
        if let Some(path) = self.project.source_path.clone() {
            let result = if path.is_dir() {
                save_mod_directory(&self.project, &path)
            } else if path.extension().and_then(|s| s.to_str()) == Some("vmod") {
                export_vmod_file(&self.project, &path)
            } else {
                Ok(())
            };
            match result {
                Ok(()) => {
                    self.project.dirty = false;
                    self.status_message = format!("{} ({})", base_message, path.display());
                }
                Err(err) => {
                    self.status_message = format!("Erro ao gravar em disco: {err}");
                }
            }
        } else {
            self.status_message = format!("{} na memoria (use Salvar Pasta ou Exportar .vmod)", base_message);
        }
    }

    fn resize_selected_structure_axis(&mut self, axis: usize, value: u32) {
        if value == 0 {
            return;
        }
        match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                if let Some(s) = self.project.static_structures.get_mut(idx) {
                    let mut next = s.size;
                    next[axis] = value;
                    s.resize_preserving_voxels(next);
                    self.structure_history.clear();
                    self.sim_canvas = None;
                    self.mark_project_dirty();
                    self.structure_preview_dirty = true;
                }
            }
            SelectedStructureKind::Procedural(idx) => {
                if let Some(p) = self.project.procedural_structures.get_mut(idx) {
                    let max_val = if axis == 1 {
                        vox_vpack::MAX_STRUCTURE_EXTENT_Y
                    } else {
                        vox_vpack::MAX_STRUCTURE_EXTENT_XZ
                    };
                    p.max_extents[axis] = value.clamp(1, max_val);
                    self.sim_canvas = None;
                    let _ = self.ensure_sim_canvas();
                    self.mark_project_dirty();
                    self.structure_preview_dirty = true;
                }
            }
        }
    }

    fn set_selected_structure_anchor_axis(&mut self, axis: usize, value: i32) {
        match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                if let Some(s) = self.project.static_structures.get_mut(idx) {
                    if s.anchor_offset[axis] != value {
                        s.anchor_offset[axis] = value;
                        this_dirty_struct(&mut self.project, &mut self.structure_preview_dirty);
                        self.revalidate();
                    }
                }
            }
            SelectedStructureKind::Procedural(idx) => {
                if let Some(p) = self.project.procedural_structures.get_mut(idx) {
                    if p.anchor_offset[axis] != value {
                        p.anchor_offset[axis] = value;
                        this_dirty_struct(&mut self.project, &mut self.structure_preview_dirty);
                        self.revalidate();
                    }
                }
            }
        }
    }

    pub fn refresh_mesh_select_items(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = build_mesh_select_items(&self.project);
        self.mesh_select
            .update(cx, |s, cx| s.set_items(SearchableVec::new(items), window, cx));
        self.sync_block_controls(window, cx);
    }

    pub fn sync_block_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(blk) = self.project.blocks.get(self.selected_block_index).cloned() {
            self.block_name_input
                .update(cx, |s, cx| s.set_value(blk.name.clone(), window, cx));
            let mesh_val: SharedString = match &blk.mesh {
                BlockMeshSpec::BuiltinCube => "builtin:cube".into(),
                BlockMeshSpec::BuiltinCross => "builtin:cross".into(),
                BlockMeshSpec::BuiltinInsetCube { inset } => {
                    let inset_str = format!("{:.4}", inset);
                    self.block_inset_input
                        .update(cx, |s, cx| s.set_value(inset_str, window, cx));
                    "builtin:inset_cube".into()
                }
                BlockMeshSpec::Vmesh(path) => path.clone().into(),
            };
            self.mesh_select
                .update(cx, |s, cx| s.set_selected_value(&mesh_val, window, cx));
            let emiss = Hsla::from(Rgba {
                r: blk.emission[0].clamp(0.0, 1.0),
                g: blk.emission[1].clamp(0.0, 1.0),
                b: blk.emission[2].clamp(0.0, 1.0),
                a: 1.0,
            });
            self.emission_color_picker
                .update(cx, |p, cx| p.set_value(emiss, window, cx));
            let slot_count = blk.texture.slot_names().len();
            if self.active_texture_slot >= slot_count {
                self.active_texture_slot = 0;
            }
        }
    }

    pub fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id_val = self.project.manifest.id.clone();
        let name_val = self.project.manifest.name.clone();
        let ver_val = self.project.manifest.version.clone();
        self.manifest_id_input
            .update(cx, |s, cx| s.set_value(id_val, window, cx));
        self.manifest_name_input
            .update(cx, |s, cx| s.set_value(name_val, window, cx));
        self.manifest_version_input
            .update(cx, |s, cx| s.set_value(ver_val, window, cx));
        let wg_pipeline = self
            .project
            .manifest
            .worldgen
            .as_ref()
            .and_then(|w| w.pipeline.clone())
            .unwrap_or_default();
        let wg_default_gen = self
            .project
            .manifest
            .worldgen
            .as_ref()
            .and_then(|w| w.default_biome_generator.clone())
            .unwrap_or_default();
        self.manifest_wg_pipeline_input
            .update(cx, |s, cx| s.set_value(wg_pipeline, window, cx));
        self.manifest_wg_default_gen_input
            .update(cx, |s, cx| s.set_value(wg_default_gen, window, cx));

        self.sync_block_controls(window, cx);

        if let Some(bio) = self.project.biomes.get(self.selected_biome_index).cloned() {
            self.biome_name_input
                .update(cx, |s, cx| s.set_value(bio.name, window, cx));
            self.biome_temp_input
                .update(cx, |s, cx| s.set_value(format!("{:.2}", bio.temperature), window, cx));
            self.biome_hum_input
                .update(cx, |s, cx| s.set_value(format!("{:.2}", bio.humidity), window, cx));
            self.biome_base_height_input
                .update(cx, |s, cx| s.set_value(format!("{:.1}", bio.base_height), window, cx));
            self.biome_sub_depth_input
                .update(cx, |s, cx| s.set_value(bio.subsurface_depth.to_string(), window, cx));
            self.biome_generator_input.update(cx, |s, cx| {
                s.set_value(bio.generator.unwrap_or_default(), window, cx)
            });
        }

        let seed_str = self.noise_params.seed.to_string();
        let cam_x_str = format!("{:.1}", self.noise_params.center_x);
        let cam_z_str = format!("{:.1}", self.noise_params.center_z);
        let scale_str = format!("{:.2}", self.noise_params.scale_blocks_per_pixel);
        self.noise_seed_input
            .update(cx, |s, cx| s.set_value(seed_str, window, cx));
        self.noise_cam_x_input
            .update(cx, |s, cx| s.set_value(cam_x_str, window, cx));
        self.noise_cam_z_input
            .update(cx, |s, cx| s.set_value(cam_z_str, window, cx));
        self.noise_scale_input
            .update(cx, |s, cx| s.set_value(scale_str, window, cx));

        if let Some(st) = self
            .project
            .static_structures
            .get(self.selected_structure_index)
            .cloned()
        {
            self.structure_name_input
                .update(cx, |s, cx| s.set_value(st.name, window, cx));
            self.struct_size_x_input
                .update(cx, |s, cx| s.set_value(st.size[0].to_string(), window, cx));
            self.struct_size_y_input
                .update(cx, |s, cx| s.set_value(st.size[1].to_string(), window, cx));
            self.struct_size_z_input
                .update(cx, |s, cx| s.set_value(st.size[2].to_string(), window, cx));
            self.struct_anchor_x_input
                .update(cx, |s, cx| s.set_value(st.anchor_offset[0].to_string(), window, cx));
            self.struct_anchor_y_input
                .update(cx, |s, cx| s.set_value(st.anchor_offset[1].to_string(), window, cx));
            self.struct_anchor_z_input
                .update(cx, |s, cx| s.set_value(st.anchor_offset[2].to_string(), window, cx));
        }
    }

    pub fn sync_biome_dynamic_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.biome_layer_inputs.clear();
        self.biome_spawn_inputs.clear();
        self.biome_custom_param_inputs.clear();
        self.biome_dynamic_subscriptions.clear();

        let Some(biome) = self.project.biomes.get(self.selected_biome_index).cloned() else {
            return;
        };

        for (pidx, &param_val) in biome.custom_params.iter().enumerate() {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |s, cx| s.set_value(format!("{:.3}", param_val), window, cx));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &input,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                            if let Some(slot) = this
                                .project
                                .biomes
                                .get_mut(this.selected_biome_index)
                                .and_then(|b| b.custom_params.get_mut(pidx))
                            {
                                *slot = v;
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        }
                    }
                },
            ));
            self.biome_custom_param_inputs.push(input);
        }

        for (lidx, layer) in biome.layers.iter().enumerate() {
            let name = cx.new(|cx| InputState::new(window, cx));
            let amplitude = cx.new(|cx| InputState::new(window, cx));
            let frequency = cx.new(|cx| InputState::new(window, cx));
            let octaves = cx.new(|cx| InputState::new(window, cx));

            name.update(cx, |s, cx| s.set_value(layer.name.clone(), window, cx));
            amplitude.update(cx, |s, cx| {
                s.set_value(format!("{:.2}", layer.amplitude), window, cx)
            });
            frequency.update(cx, |s, cx| {
                s.set_value(format!("{:.4}", layer.frequency), window, cx)
            });
            octaves.update(cx, |s, cx| s.set_value(layer.octaves.to_string(), window, cx));

            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &name,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().to_string();
                        if let Some(l) = this
                            .project
                            .biomes
                            .get_mut(this.selected_biome_index)
                            .and_then(|b| b.layers.get_mut(lidx))
                        {
                            l.name = val;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                },
            ));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &amplitude,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                            if let Some(l) = this
                                .project
                                .biomes
                                .get_mut(this.selected_biome_index)
                                .and_then(|b| b.layers.get_mut(lidx))
                            {
                                l.amplitude = v.clamp(0.0, 256.0);
                                this.mark_project_dirty();
                                this.mark_biome_visuals_dirty();
                                cx.notify();
                            }
                        }
                    }
                },
            ));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &frequency,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<f32>() {
                            if let Some(l) = this
                                .project
                                .biomes
                                .get_mut(this.selected_biome_index)
                                .and_then(|b| b.layers.get_mut(lidx))
                            {
                                l.frequency = v.clamp(0.0001, 1.0);
                                this.mark_project_dirty();
                                this.mark_biome_visuals_dirty();
                                cx.notify();
                            }
                        }
                    }
                },
            ));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &octaves,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<u32>() {
                            if let Some(l) = this
                                .project
                                .biomes
                                .get_mut(this.selected_biome_index)
                                .and_then(|b| b.layers.get_mut(lidx))
                            {
                                l.octaves = v.clamp(1, 8);
                                this.mark_project_dirty();
                                this.mark_biome_visuals_dirty();
                                cx.notify();
                            }
                        }
                    }
                },
            ));

            self.biome_layer_inputs.push(BiomeLayerInputs {
                name,
                amplitude,
                frequency,
                octaves,
            });
        }

        for (sidx, spawn) in biome.structures.iter().enumerate() {
            let chance = cx.new(|cx| InputState::new(window, cx));
            let min_y = cx.new(|cx| InputState::new(window, cx));
            let max_y = cx.new(|cx| InputState::new(window, cx));

            chance.update(cx, |s, cx| {
                s.set_value(spawn.chance_per_mille.to_string(), window, cx)
            });
            min_y.update(cx, |s, cx| {
                s.set_value(spawn.min_terrain_y.to_string(), window, cx)
            });
            max_y.update(cx, |s, cx| {
                s.set_value(spawn.max_terrain_y.to_string(), window, cx)
            });

            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &chance,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<u32>() {
                            if let Some(sp) = this
                                .project
                                .biomes
                                .get_mut(this.selected_biome_index)
                                .and_then(|b| b.structures.get_mut(sidx))
                            {
                                sp.chance_per_mille = v.min(1000);
                                this.mark_project_dirty();
                                this.biome_chunk_mesh_dirty = true;
                                this.biome_chunk_render_dirty = true;
                                cx.notify();
                            }
                        }
                    }
                },
            ));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &min_y,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<i32>() {
                            if let Some(sp) = this
                                .project
                                .biomes
                                .get_mut(this.selected_biome_index)
                                .and_then(|b| b.structures.get_mut(sidx))
                            {
                                sp.min_terrain_y = v;
                                this.mark_project_dirty();
                                this.biome_chunk_mesh_dirty = true;
                                this.biome_chunk_render_dirty = true;
                                cx.notify();
                            }
                        }
                    }
                },
            ));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &max_y,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        if let Ok(v) = state.read(cx).value().trim().parse::<i32>() {
                            if let Some(sp) = this
                                .project
                                .biomes
                                .get_mut(this.selected_biome_index)
                                .and_then(|b| b.structures.get_mut(sidx))
                            {
                                sp.max_terrain_y = v;
                                this.mark_project_dirty();
                                this.biome_chunk_mesh_dirty = true;
                                this.biome_chunk_render_dirty = true;
                                cx.notify();
                            }
                        }
                    }
                },
            ));

            self.biome_spawn_inputs.push(BiomeSpawnInputs {
                chance,
                min_y,
                max_y,
            });
        }
    }

    pub fn reset_project(
        &mut self,
        project: ModProject,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saved_blocks = project.blocks.clone();
        self.saved_biomes = project.biomes.clone();
        self.saved_static_structures = project.static_structures.clone();
        self.saved_procedural_structures = project.procedural_structures.clone();
        self.saved_scripts = project.scripts.clone();
        self.saved_worldgen_scripts = project.worldgen_scripts.clone();
        self.brush_block = project.blocks.first().map(|b| b.name.clone());
        let struct_size = project
            .static_structures
            .first()
            .map(|s| s.size)
            .unwrap_or([5, 5, 5]);
        if let Some(wg) = project.manifest.worldgen.as_ref() {
            self.noise_params.seed = wg.seed;
        }
        self.project = project;
        self.selected_block_index = 0;
        self.selected_biome_index = 0;
        self.selected_structure_index = 0;
        self.selected_script_index = 0;
        self.selected_worldgen_script_index = 0;
        self.script_compiling = false;
        self.worldgen_validating = false;
        self.block_camera = OrbitCamera::for_block();
        self.structure_camera = OrbitCamera::for_structure(struct_size);
        self.biome_chunk_camera = OrbitCamera::for_biome_chunk_128();
        self.structure_history.clear();
        self.active_slice_y = None;
        self.hover_hit = None;
        self.box_start = None;
        self.active_texture_slot = 0;
        self.thumbnails_dirty = true;
        self.block_preview_dirty = true;
        self.structure_preview_dirty = true;
        self.mark_biome_visuals_dirty();
        self.status_message = message;
        self.refresh_mesh_select_items(window, cx);
        self.sync_inputs(window, cx);
        self.sync_biome_dynamic_inputs(window, cx);
        self.sync_script_editor(window, cx);
        self.revalidate();
    }

    pub fn rebuild_asset_thumbnails(&mut self, window: &mut Window) {
        for (_, old) in std::mem::take(&mut self.texture_thumbnails) {
            let _ = window.drop_image(old);
        }
        for (_, old) in std::mem::take(&mut self.block_icons) {
            let _ = window.drop_image(old);
        }
        for (_, old) in std::mem::take(&mut self.structure_thumbnails) {
            let _ = window.drop_image(old);
        }

        for (name, tex) in &self.project.textures {
            if let Some(img) = rgba_to_render_image(tex.width, tex.height, &tex.rgba_pixels) {
                self.texture_thumbnails.insert(name.clone(), img);
            }
        }

        let icon_cam = OrbitCamera::for_block();
        for block in &self.project.blocks {
            let icon = if matches!(block.mesh, BlockMeshSpec::Vmesh(_)) {
                self.gl_renderer
                    .as_mut()
                    .and_then(|r| {
                        r.render_block_preview(
                            block,
                            &self.project.textures,
                            &self.project.vmeshes,
                            &icon_cam,
                            48,
                            48,
                        )
                        .ok()
                    })
                    .and_then(|bgra| bgra_to_render_image(48, 48, bgra))
            } else {
                self.texture_thumbnails
                    .get(block.texture.primary_name())
                    .cloned()
            };
            if let Some(img) = icon {
                self.block_icons.insert(block.name.clone(), img);
            }
        }

        for structure in &self.project.static_structures {
            let cam = OrbitCamera::for_structure(structure.size);
            if let Some(bgra) = self.gl_renderer.as_mut().and_then(|r| {
                r.render_structure_preview(
                    structure,
                    &self.project,
                    &cam,
                    None,
                    None,
                    None,
                    None,
                    96,
                    96,
                )
                .ok()
            }) {
                if let Some(img) = bgra_to_render_image(96, 96, bgra) {
                    self.structure_thumbnails
                        .insert(structure.name.clone(), img);
                }
            }
        }

        self.thumbnails_dirty = false;
    }

    pub fn refresh_viewports(&mut self, window: &mut Window) {
        if self.thumbnails_dirty {
            self.rebuild_asset_thumbnails(window);
        }

        if self.active_tab == StudioTab::Blocks && self.block_preview_dirty {
            if let (Some(renderer), Some(block)) = (
                self.gl_renderer.as_mut(),
                self.project.blocks.get(self.selected_block_index),
            ) {
                if let Ok(pixels) = renderer.render_block_preview(
                    block,
                    &self.project.textures,
                    &self.project.vmeshes,
                    &self.block_camera,
                    480,
                    360,
                ) {
                    self.block_viewport_cache
                        .update_bgra(window, 480, 360, pixels);
                }
            }
            self.block_preview_dirty = false;
        }

        if self.active_tab == StudioTab::Biomes {
            if self.noise_dirty {
                let output: NoisePreviewOutput = generate_noise_preview(
                    &self.project,
                    self.selected_biome_index,
                    &self.noise_params,
                );
                self.last_noise_stats =
                    Some((output.min_height, output.mean_height, output.max_height));
                self.noise_2d_cache
                    .update_bgra(window, output.width, output.height, output.bgra_2d);
                self.noise_cross_cache.update_bgra(
                    window,
                    output.cross_section_width,
                    output.cross_section_height,
                    output.bgra_cross_section,
                );
                self.noise_dirty = false;
            }
            if self.biome_chunk_mesh_dirty {
                if let Some(renderer) = self.gl_renderer.as_mut() {
                    renderer.rebuild_biome_chunk_128(
                        &self.project,
                        self.selected_biome_index,
                        &self.noise_params,
                    );
                }
                self.biome_chunk_mesh_dirty = false;
                self.biome_chunk_render_dirty = true;
            }
            if self.biome_chunk_render_dirty {
                if let Some(renderer) = self.gl_renderer.as_mut() {
                    if let Ok(pixels) =
                        renderer.render_biome_chunk_128_preview(&self.biome_chunk_camera, 360, 280)
                    {
                        self.biome_chunk_cache
                            .update_bgra(window, 360, 280, pixels);
                    }
                }
                self.biome_chunk_render_dirty = false;
            }
        }

        if self.active_tab == StudioTab::Structures && self.structure_preview_dirty {
            let canvas_opt = self.active_structure_canvas().cloned();
            if let (Some(renderer), Some(structure)) = (self.gl_renderer.as_mut(), canvas_opt.as_ref())
            {
                let hover_voxel = self.hover_hit.map(|h| h.voxel);
                let hover_place = if self.gameplay_mode {
                    self.hover_hit.map(|h| h.adjacent)
                } else {
                    match self.active_tool {
                        VoxelTool::Attach => self.hover_hit.map(|h| h.adjacent),
                        _ => None,
                    }
                };
                let box_preview = if self.gameplay_mode {
                    None
                } else {
                    self.box_start.zip(self.hover_hit.map(|h| h.voxel))
                };
                if let Ok(pixels) = renderer.render_structure_preview(
                    structure,
                    &self.project,
                    &self.structure_camera,
                    self.active_slice_y,
                    hover_voxel,
                    hover_place,
                    box_preview,
                    640,
                    500,
                ) {
                    self.structure_viewport_cache
                        .update_bgra(window, 640, 500, pixels);
                }
            }
            self.structure_preview_dirty = false;
        }
    }
}

impl Render for VoxModStudioApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_viewports(window);
        let theme = cx.theme().clone();
        let error_count = self
            .validation_issues
            .iter()
            .filter(|i| i.severity == ValidationSeverity::Error)
            .count();
        let dirty_mark = if self.project.dirty { "*" } else { "" };
        let title_badge = format!(
            "Vox Mod Studio — {} v{}{}",
            self.project.manifest.id, self.project.manifest.version, dirty_mark
        );

        let body = match self.active_tab {
            StudioTab::Blocks => render_blocks_tab(self, window, cx).into_any_element(),
            StudioTab::Biomes => render_biomes_tab(self, window, cx).into_any_element(),
            StudioTab::Structures => render_structures_tab(self, window, cx).into_any_element(),
            StudioTab::Scripts => render_scripts_tab(self, window, cx).into_any_element(),
            StudioTab::Manifest => render_manifest_tab(self, window, cx).into_any_element(),
        };

        div()
            .track_focus(&self.root_focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key.eq_ignore_ascii_case("escape") && this.gameplay_mode {
                    this.disable_gameplay_mode(cx);
                }
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.secondary)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Label::new(title_badge).text_sm())
                            .child(
                                Button::new("btn-new-mod")
                                    .label("Novo Mod")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.reset_project(
                                            ModProject::new_starter(),
                                            "Novo mod criado".to_string(),
                                            window,
                                            cx,
                                        );
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("btn-open-dir")
                                    .label("Abrir Pasta")
                                    .on_click(cx.listener(|_, _, window, cx| {
                                        cx.spawn_in(window, async move |this, cx| {
                                            if let Some(handle) =
                                                rfd::AsyncFileDialog::new().pick_folder().await
                                            {
                                                let dir = handle.path().to_path_buf();
                                                let loaded = load_mod_directory(&dir);
                                                let _ = this.update_in(cx, |this, window, cx| {
                                                    match loaded {
                                                        Ok(proj) => {
                                                            let msg = format!(
                                                                "Mod '{}' carregado de {}",
                                                                proj.manifest.id,
                                                                dir.display()
                                                            );
                                                            this.reset_project(
                                                                proj, msg, window, cx,
                                                            );
                                                        }
                                                        Err(err) => {
                                                            this.status_message = format!(
                                                                "Erro ao abrir pasta: {err}"
                                                            );
                                                        }
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .detach();
                                    })),
                            )
                            .child(
                                Button::new("btn-open-vmod")
                                    .label("Abrir .vmod")
                                    .on_click(cx.listener(|_, _, window, cx| {
                                        cx.spawn_in(window, async move |this, cx| {
                                            if let Some(handle) = rfd::AsyncFileDialog::new()
                                                .add_filter("Vox Mod", &["vmod"])
                                                .pick_file()
                                                .await
                                            {
                                                let path = handle.path().to_path_buf();
                                                let loaded = load_vmod_file(&path);
                                                let _ = this.update_in(cx, |this, window, cx| {
                                                    match loaded {
                                                        Ok(proj) => {
                                                            let msg = format!(
                                                                "Pacote '{}' carregado de {}",
                                                                proj.manifest.id,
                                                                path.display()
                                                            );
                                                            this.reset_project(
                                                                proj, msg, window, cx,
                                                            );
                                                        }
                                                        Err(err) => {
                                                            this.status_message = format!(
                                                                "Erro ao abrir .vmod: {err}"
                                                            );
                                                        }
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .detach();
                                    })),
                            )
                            .child(
                                Button::new("btn-save-dir")
                                    .label("Salvar Pasta")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(dir) = this
                                            .project
                                            .source_path
                                            .clone()
                                            .filter(|p| p.is_dir())
                                        {
                                            match save_mod_directory(&this.project, &dir) {
                                                Ok(()) => {
                                                    this.project.dirty = false;
                                                    this.saved_blocks = this.project.blocks.clone();
                                                    this.saved_biomes = this.project.biomes.clone();
                                                    this.saved_static_structures =
                                                        this.project.static_structures.clone();
                                                    this.status_message = format!(
                                                        "Mod salvo em {}",
                                                        dir.display()
                                                    );
                                                }
                                                Err(err) => {
                                                    this.status_message =
                                                        format!("Erro ao salvar: {err}");
                                                }
                                            }
                                            cx.notify();
                                        } else {
                                            cx.spawn_in(window, async move |this, cx| {
                                                if let Some(handle) =
                                                    rfd::AsyncFileDialog::new().pick_folder().await
                                                {
                                                    let dir = handle.path().to_path_buf();
                                                    let _ =
                                                        this.update_in(cx, |this, _, cx| {
                                                            match save_mod_directory(
                                                                &this.project,
                                                                &dir,
                                                            ) {
                                                                Ok(()) => {
                                                                    this.project.dirty = false;
                                                                    this.project.source_path =
                                                                        Some(dir.clone());
                                                                    this.saved_blocks =
                                                                        this.project.blocks.clone();
                                                                    this.saved_biomes =
                                                                        this.project.biomes.clone();
                                                                    this.saved_static_structures =
                                                                        this.project
                                                                            .static_structures
                                                                            .clone();
                                                                    this.saved_procedural_structures =
                                                                        this.project
                                                                            .procedural_structures
                                                                            .clone();
                                                                    this.saved_scripts =
                                                                        this.project.scripts.clone();
                                                                    this.status_message = format!(
                                                                        "Mod salvo em {}",
                                                                        dir.display()
                                                                    );
                                                                }
                                                                Err(err) => {
                                                                    this.status_message = format!(
                                                                        "Erro ao salvar: {err}"
                                                                    );
                                                                }
                                                            }
                                                            cx.notify();
                                                        });
                                                }
                                            })
                                            .detach();
                                        }
                                    })),
                            )
                            .child(
                                Button::new("btn-export-vmod")
                                    .primary()
                                    .label("Exportar .vmod")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let default_name =
                                            format!("{}.vmod", this.project.manifest.id);
                                        cx.spawn_in(window, async move |this, cx| {
                                            if let Some(handle) = rfd::AsyncFileDialog::new()
                                                .set_file_name(&default_name)
                                                .add_filter("Vox Mod", &["vmod"])
                                                .save_file()
                                                .await
                                            {
                                                let path = handle.path().to_path_buf();
                                                let _ = this.update_in(cx, |this, _, cx| {
                                                    match export_vmod_file(&this.project, &path) {
                                                        Ok(()) => {
                                                            this.status_message = format!(
                                                                "Exportado .vmod em {}",
                                                                path.display()
                                                            );
                                                        }
                                                        Err(err) => {
                                                            this.status_message = format!(
                                                                "Erro ao exportar .vmod: {err}"
                                                            );
                                                        }
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .detach();
                                    })),
                            ),
                    )
                    .child(
                        Label::new(if error_count == 0 {
                            "Validacao: OK".to_string()
                        } else {
                            format!("Validacao: {} erro(s)", error_count)
                        })
                        .text_sm(),
                    ),
            )
            .child(
                div()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        TabBar::new("studio-main-tabs")
                            .selected_index(self.active_tab as usize)
                            .on_click(cx.listener(|this, index: &usize, _, cx| {
                                this.active_tab = StudioTab::from_index(*index);
                                this.block_preview_dirty = true;
                                this.structure_preview_dirty = true;
                                this.mark_biome_visuals_dirty();
                                cx.notify();
                            }))
                            .child(
                                Tab::new()
                                    .label(format!("Blocos ({})", self.project.blocks.len())),
                            )
                            .child(
                                Tab::new()
                                    .label(format!("Biomas ({})", self.project.biomes.len())),
                            )
                            .child(Tab::new().label(format!(
                                "Estruturas ({})",
                                self.project.static_structures.len()
                                    + self.project.procedural_structures.len()
                            )))
                            .child(Tab::new().label(format!(
                                "Scripts Wasm ({})",
                                self.project.scripts.len()
                            )))
                            .child(Tab::new().label("Manifesto & Validacao")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(body),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(theme.border)
                    .bg(theme.secondary)
                    .child(Label::new(self.status_message.clone()).text_xs())
                    .child(
                        Label::new(format!(
                            "Texturas: {} | Malhas .vmesh: {} | OpenGL: {}",
                            self.project.textures.len(),
                            self.project.vmeshes.len(),
                            if self.gl_renderer.is_some() {
                                "Ativo"
                            } else {
                                "Indisponivel"
                            }
                        ))
                        .text_xs(),
                    ),
            )
    }
}

fn this_dirty_struct(project: &mut ModProject, preview_dirty: &mut bool) {
    project.dirty = true;
    *preview_dirty = true;
}

fn build_mesh_select_items(project: &ModProject) -> Vec<SharedString> {
    let mut items: Vec<SharedString> = vec![
        "builtin:cube".into(),
        "builtin:cross".into(),
        "builtin:inset_cube".into(),
    ];
    for key in project.vmeshes.keys() {
        items.push(key.clone().into());
    }
    items
}

fn load_initial_project(initial_path: Option<PathBuf>) -> (ModProject, String) {
    if let Some(path) = initial_path {
        if path.is_dir() {
            if let Ok(proj) = load_mod_directory(&path) {
                return (proj, format!("Mod aberto de {}", path.display()));
            }
        } else if path.is_file() {
            if let Ok(proj) = load_vmod_file(&path) {
                return (proj, format!("Pacote .vmod aberto de {}", path.display()));
            }
        }
    }

    let core_candidates = [
        Path::new("mods/core").to_path_buf(),
        Path::new("../../mods/core").to_path_buf(),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../mods/core"),
    ];
    for candidate in core_candidates {
        if candidate.join("mod.json").is_file() {
            if let Ok(proj) = load_mod_directory(&candidate) {
                return (
                    proj,
                    format!("Mod 'core' carregado de {}", candidate.display()),
                );
            }
        }
    }

    (
        ModProject::new_starter(),
        "Novo mod inicial criado".to_string(),
    )
}
