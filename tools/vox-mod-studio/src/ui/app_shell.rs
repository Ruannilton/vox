use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, IndexPath};
use gpui_kit::*;

use crate::gl_renderer::{GlSceneRenderer, OrbitCamera};
use crate::io::{export_vmod_file, load_mod_directory, load_vmod_file, save_mod_directory};
use crate::model::{
    BiomeAsset, BlockAsset, BlockMeshSpec, ModProject, StaticStructureAsset, ValidationIssue,
    ValidationSeverity, WorldgenConfig, validate_project,
};
use crate::noise_preview::{NoisePreviewOutput, NoisePreviewParams, generate_noise_preview};
use crate::ui::biomes_tab::render_biomes_tab;
use crate::ui::blocks_tab::render_blocks_tab;
use crate::ui::manifest_tab::render_manifest_tab;
use crate::ui::structures_tab::render_structures_tab;
use crate::ui::viewport_image::{
    ViewportImageCache, bgra_to_render_image, rgba_to_render_image,
};
use crate::voxel_picker::{StructureHistory, VoxelPickHit, VoxelTool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StudioTab {
    Blocks = 0,
    Biomes = 1,
    Structures = 2,
    Manifest = 3,
}

impl StudioTab {
    pub fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Blocks,
            1 => Self::Biomes,
            2 => Self::Structures,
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

    pub active_tab: StudioTab,
    pub selected_block_index: usize,
    pub selected_biome_index: usize,
    pub selected_structure_index: usize,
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
        ];

        let mut app = Self {
            project,
            saved_blocks,
            saved_biomes,
            saved_static_structures,
            active_tab: StudioTab::Blocks,
            selected_block_index: 0,
            selected_biome_index: 0,
            selected_structure_index: 0,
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
            _subscriptions: subscriptions,
        };
        app.sync_inputs(window, cx);
        app.sync_biome_dynamic_inputs(window, cx);
        app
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
        self.revalidate();
        self.status_message = "Edicoes de biomas descartadas".to_string();
    }

    pub fn save_structures_edits(&mut self) {
        self.saved_static_structures = self.project.static_structures.clone();
        self.thumbnails_dirty = true;
        self.persist_if_backed("Edicoes de estruturas salvas");
    }

    pub fn discard_structures_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project.static_structures = self.saved_static_structures.clone();
        self.selected_structure_index = self
            .selected_structure_index
            .min(self.project.static_structures.len().saturating_sub(1));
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
        if let Some(s) = self
            .project
            .static_structures
            .get_mut(self.selected_structure_index)
        {
            let mut next = s.size;
            next[axis] = value;
            s.resize_preserving_voxels(next);
            self.structure_history.clear();
            self.mark_project_dirty();
            self.structure_preview_dirty = true;
        }
    }

    fn set_selected_structure_anchor_axis(&mut self, axis: usize, value: i32) {
        if let Some(s) = self
            .project
            .static_structures
            .get_mut(self.selected_structure_index)
        {
            if s.anchor_offset[axis] != value {
                s.anchor_offset[axis] = value;
                this_dirty_struct(&mut self.project, &mut self.structure_preview_dirty);
                self.revalidate();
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
        self.biome_dynamic_subscriptions.clear();

        let Some(biome) = self.project.biomes.get(self.selected_biome_index).cloned() else {
            return;
        };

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
            if let (Some(renderer), Some(structure)) = (
                self.gl_renderer.as_mut(),
                self.project.static_structures.get(self.selected_structure_index),
            ) {
                let hover_voxel = self.hover_hit.map(|h| h.voxel);
                let hover_place = match self.active_tool {
                    VoxelTool::Attach => self.hover_hit.map(|h| h.adjacent),
                    _ => None,
                };
                let box_preview = self.box_start.zip(self.hover_hit.map(|h| h.voxel));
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
            StudioTab::Manifest => render_manifest_tab(self, window, cx).into_any_element(),
        };

        div()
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
                                "Estruturas Estaticas ({})",
                                self.project.static_structures.len()
                            )))
                            .child(Tab::new().label("Manifesto & Validacao")),
                    ),
            )
            .child(div().flex_1().overflow_hidden().child(body))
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
