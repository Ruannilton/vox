use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{EditorState, Input, InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::slider::SliderEvent;
use gpui_kit::component::IndexPath;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde::{Deserialize, Serialize};

use crate::arguments::{StudioArguments, export_file_name, new_mod_project};
use crate::atmosphere_model::{
    ATMOSPHERE_COLOR_FIELDS, ATMOSPHERE_NUMBER_FIELDS, AtmosphereColorField, AtmosphereNumberField,
    format_color, parse_color,
};
use crate::disk_index::{DiskCategory, save_single_item};
use crate::docs_launcher::{SdkDocSection, open_sdk_docs_in_browser};
use crate::gl_renderer::{GlSceneRenderer, OrbitCamera};
use crate::ide_project::{
    IdeLanguageProject, ecs_module_sources, open_in_vscode, prepare_language_project,
    reload_scripts_from_disk, resolve_work_root,
};
use crate::io::{
    export_vmod_file, load_mod_directory, load_vmod_file, save_mod_directory,
    save_single_ecs_component_file, save_single_ecs_system_file,
};
use crate::item_folders::{FolderCollection, ProjectFolders, collection_item_names};
use crate::model::{
    BiomeAsset, BlockAsset, BlockMeshSpec, ModProject, ProceduralStructureAsset, ScriptAsset,
    ScriptLanguage, StaticStructureAsset, ValidationIssue, ValidationSeverity, WorldgenConfig,
    WorldgenGraphAsset, WorldgenScriptAsset, validate_project,
};
use crate::noise_preview::{
    NoisePreviewMode, NoisePreviewOutput, NoisePreviewParams, generate_graph_preview, generate_noise_preview,
};
use crate::presets::{
    BLOCK_PRESETS, BlockPresetKind, MOB_PRESETS, MobPresetKind, PresetDescriptor,
    STRUCTURE_PRESETS, StructurePresetKind, VEGETATION_PRESETS, build_block_preset, build_mob_preset,
    build_procedural_tree_preset, build_static_tree_preset, next_unique_name,
};
use crate::ecs_disk::EcsSourceLedger;
use crate::ecs_modules::{component_module_name, system_module_name};
use crate::slang_validator::{
    slang_biome_generator_template, slang_world_pipeline_template, validate_worldgen_slang,
};
use crate::texture_frames::texture_frame_at;
use crate::ui::app_shell_audio::{AudioChoiceTarget, AudioEditorState};
use crate::ui::app_shell_ecs::replaced_on_disk_note;
use crate::ui::app_shell_mob_spawn::{MobSpawnEditorState, MobSpawnNumber};
use crate::ui::app_shell_ores::OreEditorState;
use crate::ui::app_shell_texture_animation::{TextureAnimationEditorState, TextureAnimationNumber};
use crate::ui::app_shell_vegetation::{VegetationEditorState, VegetationNumber};
use crate::ui::app_shell_wfc::WfcEditorState;
use crate::ui::audio_form::render_audio_choice_popover;
use crate::ui::audio_tab::render_audio_tab;
use crate::ui::biomes_tab::render_biomes_tab;
use crate::ui::blocks_tab::render_blocks_tab;
use crate::ui::controls::{
    NumericSliderConfig, NumericSliderField, SearchableOption, create_searchable_select,
    sync_searchable_select,
};
use crate::ui::ecs_tab::render_ecs_tab;
use crate::ui::folder_list::{
    FolderNamePurpose, ItemRenameOrigin, folder_collection_of, folder_collection_of_tab,
};
use crate::ui::graphs_tab::{
    copy_nodes_to_clipboard, create_template_graph_document, default_node_for_kind,
    delete_nodes_from_document, filtered_quick_add_node_kinds, input_pins_for_kind,
    node_has_output, nodes_in_selection_box, noise_type_options, paste_clipboard_into_document,
    preview_mode_options, render_graphs_tab, sub_op_options_for_kind,
};
use crate::ui::manifest_tab::render_manifest_tab;
use crate::ui::mobs_tab::{parse_mob_rig_for_key, render_mobs_tab, sorted_mob_keys};
use crate::ui::scripts_tab::render_scripts_tab;
use crate::ui::structures_tab::render_structures_tab;
use crate::ui::ores_tab::render_ores_tab;
use crate::ui::vegetation_tab::render_vegetation_tab;
use crate::ui::viewport_image::{ViewportImageCache, bgra_to_render_image, rgba_to_render_image};
use crate::voxel_picker::{StructureHistory, VoxelPickHit, VoxelTool};
use crate::wasm_compiler::{
    compile_ecs_script_to_wasm, compile_script_to_wasm, compile_unified_mod_ecs_to_wasm,
    starter_ecs_template, starter_template,
};
use crate::wasm_simulator::{
    SimEcsContext, SimRunContext, StudioWasmSimulator, apply_emitted_to_canvas,
    apply_mutations_to_canvas, build_block_table, build_structure_table,
};
use crate::wfc_structure::WfcStructureAsset;

const MAX_CAVE_BIOME_DEPTH: u32 = 160;
const BIOME_CHUNK_FALLBACK_RENDER_SIZE: [u32; 2] = [360, 280];
const BIOME_CHUNK_MAX_RENDER_SIDE: f32 = 1280.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectedStructureKind {
    Static(usize),
    Procedural(usize),
    Wfc(usize),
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
    Ores = 9,
    Mobs = 3,
    Ecs = 4,
    Scripts = 5,
    WorldgenGraphs = 6,
    Manifest = 7,
    Vegetation = 8,
    Audio = 10,
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphCenterView {
    NodeEditor,
    Voxel3D,
    Map2D,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingGraphPin {
    Output { node_id: u32 },
    Input { node_id: u32, slot: u32 },
}

#[derive(Clone, Copy, Debug)]
pub struct GraphQuickAddMenu {
    pub canvas_pos: [f32; 2],
    pub world_pos: [f32; 2],
    pub pending_pin: Option<PendingGraphPin>,
}

#[derive(Clone, Debug)]
pub struct GraphClipboard {
    pub nodes: Vec<vox_vpack::NoiseGraphNode>,
    pub connections: Vec<vox_vpack::NoiseConnection>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListCollectionKind {
    Blocks,
    Biomes,
    Structures,
    WfcPieces,
    Mobs,
    Vegetation,
    Sounds,
    EcsComponents,
    EcsSystems,
    EcsSources,
    Scripts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberFieldTarget {
    GraphOctaves,
    GraphSeedOffset,
    GraphParam(usize),
    Vegetation(VegetationNumber),
    MobSpawn(MobSpawnNumber),
    TextureAnimation(TextureAnimationNumber),
    Audio(usize),
}

#[derive(Clone, Debug)]
pub enum ActivePopover {
    FileMenu,
    NumberFieldConfig {
        target: NumberFieldTarget,
        pos: Point<Pixels>,
    },
    AddBlockMenu {
        pos: Point<Pixels>,
    },
    AddMobMenu {
        pos: Point<Pixels>,
    },
    AddVegetationMenu {
        pos: Point<Pixels>,
    },
    AddStructureMenu {
        pos: Point<Pixels>,
    },
    BiomeNoiseCamera {
        pos: Point<Pixels>,
    },
    FolderMenu {
        collection: FolderCollection,
        folder: String,
        pos: Point<Pixels>,
    },
    MoveToFolder {
        collection: FolderCollection,
        items: Vec<String>,
        pos: Point<Pixels>,
    },
    FolderName {
        collection: FolderCollection,
        purpose: FolderNamePurpose,
        pos: Point<Pixels>,
    },
    AudioChoice {
        target: AudioChoiceTarget,
        pos: Point<Pixels>,
    },
}

#[derive(Clone, Debug)]
pub struct ListContextMenu {
    pub kind: ListCollectionKind,
    pub index: usize,
    pub pos: Point<Pixels>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StudioLayoutPrefs {
    pub nav_width: f32,
    pub inspector_width: f32,
    pub dock_height: f32,
    pub dock_collapsed: bool,
    pub inspector_collapsed: bool,
    pub collapsed_sections: BTreeSet<String>,
}

impl Default for StudioLayoutPrefs {
    fn default() -> Self {
        Self {
            nav_width: crate::ui::theme::NAV_DEFAULT_WIDTH,
            inspector_width: crate::ui::theme::INSPECTOR_DEFAULT_WIDTH,
            dock_height: crate::ui::theme::DOCK_DEFAULT_HEIGHT,
            dock_collapsed: false,
            inspector_collapsed: false,
            collapsed_sections: BTreeSet::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragMode {
    None,
    OrbitBlock,
    OrbitMob,
    OrbitStructure,
    PanStructure,
    OrbitBiomeChunk,
    PanBiomeChunk,
    DragGraphNode,
    PanGraphCanvas,
    BoxSelectGraphNodes,
    OrbitGraphChunk,
    PanGraphChunk,
    ResizeNavPanel,
    ResizeInspectorPanel,
    ResizeBottomDock,
    ScrubNumberField {
        target: NumberFieldTarget,
        start_x: f32,
        start_value: f32,
    },
}

pub struct BiomeLayerInputs {
    pub name: Entity<InputState>,
    pub amplitude: Entity<InputState>,
    pub frequency: Entity<InputState>,
    pub octaves: Entity<InputState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtmosphereInputField {
    Color(AtmosphereColorField),
    Number(AtmosphereNumberField),
}

pub struct BiomeSpawnInputs {
    pub chance: Entity<InputState>,
    pub min_y: Entity<InputState>,
    pub max_y: Entity<InputState>,
}

pub struct EcsFieldRowInputs {
    pub name: Entity<InputState>,
    pub default: Entity<InputState>,
    pub enum_variants: Entity<InputState>,
}

pub struct VoxModStudioApp {
    pub project: ModProject,
    pub saved_blocks: Vec<BlockAsset>,
    pub saved_biomes: Vec<BiomeAsset>,
    saved_folders: ProjectFolders,
    pub(crate) folder_name_input: Entity<InputState>,
    pub(crate) folder_name_error: Option<String>,
    pub(crate) item_rename_origin: Option<ItemRenameOrigin>,
    pub saved_static_structures: Vec<StaticStructureAsset>,
    pub saved_procedural_structures: Vec<ProceduralStructureAsset>,
    pub saved_wfc_structures: Vec<WfcStructureAsset>,
    pub saved_scripts: Vec<ScriptAsset>,
    pub saved_mob_definitions: BTreeMap<String, String>,
    pub(crate) vegetation_editor: VegetationEditorState,
    pub(crate) ore_editor: OreEditorState,
    pub(crate) audio_editor: AudioEditorState,
    pub(crate) mob_spawn_editor: MobSpawnEditorState,
    pub(crate) texture_animation_editor: TextureAnimationEditorState,
    pub saved_mob_rigs: BTreeMap<String, String>,
    pub saved_blockbench_models: BTreeMap<String, String>,
    pub saved_ecs_components: Vec<crate::model::ComponentSchemaAsset>,
    pub saved_ecs_systems: Vec<crate::model::SystemSchemaAsset>,

    pub active_tab: StudioTab,
    pub selected_block_index: usize,
    pub selected_biome_index: usize,
    pub selected_structure_index: usize,
    pub selected_structure: SelectedStructureKind,
    pub(crate) wfc_editor: WfcEditorState,
    pub selected_script_index: usize,
    pub last_ide_work_root: Option<PathBuf>,
    pub last_ide_project_path: Option<PathBuf>,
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
    pub(crate) close_prompt_open: bool,
    pub(crate) unsaved_memory_items: bool,
    pub status_message: String,
    library_directory: Option<PathBuf>,
    pub validation_issues: Vec<ValidationIssue>,

    pub gl_renderer: Option<GlSceneRenderer>,
    pub block_camera: OrbitCamera,
    pub mob_camera: OrbitCamera,
    pub structure_camera: OrbitCamera,
    pub biome_chunk_camera: OrbitCamera,
    pub(crate) biome_chunk_viewport_bounds: Bounds<Pixels>,
    biome_chunk_framed_scene: Option<(usize, NoisePreviewMode)>,

    pub block_viewport_cache: ViewportImageCache,
    pub mob_viewport_cache: ViewportImageCache,
    pub structure_viewport_cache: ViewportImageCache,
    pub biome_chunk_cache: ViewportImageCache,
    pub noise_2d_cache: ViewportImageCache,
    pub noise_cross_cache: ViewportImageCache,

    pub texture_thumbnails: BTreeMap<String, Arc<RenderImage>>,
    pub block_icons: BTreeMap<String, Arc<RenderImage>>,
    pub structure_thumbnails: BTreeMap<String, Arc<RenderImage>>,
    pub thumbnails_dirty: bool,

    pub block_preview_dirty: bool,
    pub mob_preview_dirty: bool,
    pub mob_view_mode: usize,
    pub mob_dock_mode: usize,
    pub selected_mob_index: usize,
    pub selected_mob_anim_index: Option<usize>,
    pub mob_anim_playing: bool,
    pub mob_anim_loop: bool,
    pub mob_anim_speed_index: usize,
    pub mob_anim_time: f32,
    pub mob_anim_generation: u64,
    pub ecs_sub_mode: usize,
    pub ecs_origin_filter: usize,
    pub selected_ecs_component_id: Option<String>,
    pub selected_ecs_system_index: usize,
    pub ecs_component_filter_input: Entity<InputState>,
    pub ecs_system_filter_input: Entity<InputState>,
    pub ecs_comp_id_input: Entity<InputState>,
    pub ecs_comp_struct_input: Entity<InputState>,
    pub ecs_comp_display_input: Entity<InputState>,
    pub ecs_comp_category_input: Entity<InputState>,
    pub ecs_field_inputs: Vec<EcsFieldRowInputs>,
    pub component_attach_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub attachment_field_inputs: BTreeMap<String, Entity<InputState>>,
    pub ecs_unified_code_editor: Entity<EditorState>,
    pub(crate) selected_ecs_source: String,
    pub(crate) ecs_active_source: Option<String>,
    pub(crate) ecs_ledger: EcsSourceLedger,
    pub(crate) ecs_source_filter_input: Entity<InputState>,
    pub(crate) ecs_source_name_input: Entity<InputState>,
    pub(crate) saved_ecs_scripts: Vec<ScriptAsset>,
    pub suppress_ecs_code_sync: bool,
    pub ecs_compiling: bool,
    pub ecs_wasm_stale: bool,
    pub ecs_last_compile_log: String,
    pub ecs_sys_id_input: Entity<InputState>,
    pub ecs_sys_fn_input: Entity<InputState>,
    pub ecs_sys_period_input: Entity<InputState>,
    pub ecs_sys_phase_input: Entity<InputState>,
    pub ecs_sys_add_col_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub ecs_sys_msg_read_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub ecs_sys_msg_write_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub ecs_sys_route_kind_index: usize,
    pub ecs_sys_route_value_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub event_bind_system_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub(crate) ecs_dynamic_subscriptions: Vec<Subscription>,
    pub(crate) attachment_dynamic_subscriptions: Vec<Subscription>,
    pub structure_preview_dirty: bool,
    pub structure_preview_slope: bool,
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
    pub manifest_wg_terrain_graph_input: Entity<InputState>,
    pub manifest_wg_erosion_graph_input: Entity<InputState>,
    pub manifest_wg_temperature_graph_input: Entity<InputState>,
    pub manifest_wg_humidity_graph_input: Entity<InputState>,
    pub manifest_wg_sea_level_input: Entity<InputState>,
    pub manifest_wg_lapse_rate_input: Entity<InputState>,
    pub manifest_wg_height_scale_input: Entity<InputState>,
    pub manifest_wg_cliff_slope_input: Entity<InputState>,

    pub selected_graph_index: usize,
    pub selected_graph_node_id: Option<u32>,
    pub selected_graph_node_ids: BTreeSet<u32>,
    pub graph_selection_box: Option<([f32; 2], [f32; 2])>,
    pub graph_clipboard: Option<GraphClipboard>,
    pub graph_center_view: GraphCenterView,
    pub graph_pending_pin: Option<PendingGraphPin>,
    pub graph_quick_add_menu: Option<GraphQuickAddMenu>,
    pub graph_quick_add_filter_input: Entity<InputState>,
    pub graph_right_press_pos: Option<Point<Pixels>>,
    pub graph_canvas_pan: [f32; 2],
    pub graph_canvas_zoom: f32,
    pub graph_canvas_bounds: Bounds<Pixels>,
    pub graph_cursor_canvas_pos: Option<[f32; 2]>,
    pub graph_preview_world_mode: bool,
    pub graph_chunk_camera: OrbitCamera,
    pub graph_chunk_cache: ViewportImageCache,
    pub graph_chunk_mesh_dirty: bool,
    pub graph_chunk_render_dirty: bool,
    pub suppress_graph_inspector_sync: bool,
    pub graph_preview_2d_cache: ViewportImageCache,
    pub graph_preview_cross_cache: ViewportImageCache,
    pub graph_preview_dirty: bool,
    pub last_graph_preview_stats: Option<(f32, f32, f32)>,
    pub graph_node_noise_type_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub graph_node_sub_op_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub graph_node_subgraph_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub graph_preview_mode_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub graph_node_octaves_slider: NumericSliderField,
    pub graph_node_seed_offset_slider: NumericSliderField,
    pub graph_node_param0_slider: NumericSliderField,
    pub graph_node_param1_slider: NumericSliderField,
    pub graph_node_param2_slider: NumericSliderField,
    pub graph_node_param3_slider: NumericSliderField,
    graph_slider_subscriptions: Vec<Subscription>,

    pub block_name_input: Entity<InputState>,
    pub block_filter_input: Entity<InputState>,
    pub texture_filter_input: Entity<InputState>,
    pub block_inset_input: Entity<InputState>,
    pub block_tags_input: Entity<InputState>,
    pub mob_filter_input: Entity<InputState>,
    pub mob_name_input: Entity<InputState>,
    pub suppress_mob_name_sync: bool,
    pub mob_rig_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub mob_extents_input: Entity<InputState>,
    pub mob_step_up_input: Entity<InputState>,
    pub mob_walk_speed_input: Entity<InputState>,
    pub mob_flee_speed_input: Entity<InputState>,
    pub mob_edible_tags_input: Entity<InputState>,
    pub mesh_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub emission_color_picker: Entity<ColorPickerState>,

    pub biome_name_input: Entity<InputState>,
    pub biome_filter_input: Entity<InputState>,
    pub biome_temp_input: Entity<InputState>,
    pub biome_hum_input: Entity<InputState>,
    pub biome_base_height_input: Entity<InputState>,
    pub biome_sub_depth_input: Entity<InputState>,
    pub biome_ideal_height_input: Entity<InputState>,
    pub biome_cave_depth_inputs: [Entity<InputState>; 2],
    pub biome_height_weight_input: Entity<InputState>,
    pub biome_generator_input: Entity<InputState>,
    pub biome_custom_param_inputs: Vec<Entity<InputState>>,
    pub biome_atmosphere_inputs: Vec<(AtmosphereInputField, Entity<InputState>)>,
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
    pub struct_fit_inputs: [Entity<InputState>; 5],
    pub sim_tick_period_input: Entity<InputState>,

    pub script_filter_input: Entity<InputState>,
    pub script_name_input: Entity<InputState>,
    pub script_code_editor: Entity<EditorState>,
    pub script_editor_mode: ScriptEditorMode,
    pub selected_worldgen_script_index: usize,
    pub saved_worldgen_scripts: Vec<WorldgenScriptAsset>,
    pub worldgen_validating: bool,

    pub saved_manifest: crate::model::ModManifest,
    pub layout_prefs: StudioLayoutPrefs,
    pub active_popover: Option<ActivePopover>,
    pub list_context_menu: Option<ListContextMenu>,
    pub structure_filter_input: Entity<InputState>,
    pub graph_filter_input: Entity<InputState>,
    pub biome_color_map_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub biome_generator_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub biome_surface_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub biome_subsurface_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub biome_deep_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub biome_plant_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub block_tint_mask_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub fuel_depleted_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub structures_dock_tab: usize,
    pub resize_drag_start_pos: f32,
    pub resize_drag_start_size: f32,

    _subscriptions: Vec<Subscription>,
}

impl VoxModStudioApp {
    pub(crate) fn new(
        arguments: StudioArguments,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (project, status_message) = load_initial_project(&arguments);
        let saved_blocks = project.blocks.clone();
        let saved_biomes = project.biomes.clone();
        let saved_folders = project.folders.clone();
        let folder_name_input = cx.new(|cx| InputState::new(window, cx));
        let saved_static_structures = project.static_structures.clone();
        let saved_procedural_structures = project.procedural_structures.clone();
        let saved_wfc_structures = project.wfc_structures.clone();
        let saved_scripts = project.scripts.clone();
        let saved_mob_definitions = project.mob_definitions.clone();
        let saved_mob_rigs = project.mob_rigs.clone();
        let saved_blockbench_models = project.blockbench_models.clone();
        let saved_ecs_components = project.ecs_components.clone();
        let saved_ecs_systems = project.ecs_systems.clone();
        let saved_ecs_scripts = project.ecs_scripts.clone();
        let saved_worldgen_scripts = project.worldgen_scripts.clone();
        let initial_ecs_component_id = project.ecs_components.first().map(|comp| comp.id.clone());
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
        let block_tags_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("edible_grass, ..."));
        let mob_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar mobs..."));
        let mob_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("nome_do_mob"));
        let mob_rig_items = build_mob_rig_select_items(&project);
        let mob_rig_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(mob_rig_items),
                None,
                window,
                cx,
            )
            .searchable(true)
        });
        let mob_extents_input = cx.new(|cx| InputState::new(window, cx).placeholder("0.45, 0.55, 0.45"));
        let mob_step_up_input = cx.new(|cx| InputState::new(window, cx).placeholder("1"));
        let mob_walk_speed_input = cx.new(|cx| InputState::new(window, cx).placeholder("2.8"));
        let mob_flee_speed_input = cx.new(|cx| InputState::new(window, cx).placeholder("5.2"));
        let mob_edible_tags_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("edible_grass"));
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
        let biome_ideal_height_input = cx.new(|cx| InputState::new(window, cx));
        let biome_cave_depth_inputs =
            std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let biome_height_weight_input = cx.new(|cx| InputState::new(window, cx));
        let biome_generator_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("(padrao do mod)"));
        let manifest_wg_pipeline_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("ex.: core:CoreTopographicPipeline"));
        let manifest_wg_default_gen_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("ex.: core:CoreLayeredBiomeGen"));
        let manifest_wg_terrain_graph_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("ex.: core:base_terrain"));
        let manifest_wg_erosion_graph_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("ex.: core:erosion"));
        let manifest_wg_temperature_graph_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("ex.: core:temperature"));
        let manifest_wg_humidity_graph_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("ex.: core:humidity"));
        let manifest_wg_sea_level_input = cx.new(|cx| InputState::new(window, cx));
        let manifest_wg_lapse_rate_input = cx.new(|cx| InputState::new(window, cx));
        let manifest_wg_height_scale_input = cx.new(|cx| InputState::new(window, cx));
        let manifest_wg_cliff_slope_input = cx.new(|cx| InputState::new(window, cx));

        let graph_node_noise_type_select =
            create_searchable_select(noise_type_options(), Some("0"), window, cx);
        let graph_node_sub_op_select = create_searchable_select(
            sub_op_options_for_kind(vox_vpack::NoiseNodeKind::Noise2D),
            Some("0"),
            window,
            cx,
        );
        let initial_subgraph_options: Vec<SearchableOption> = project
            .worldgen_graphs
            .iter()
            .map(|g| SearchableOption::new(g.document.id.clone(), g.document.id.clone()))
            .collect();
        let graph_node_subgraph_select =
            create_searchable_select(initial_subgraph_options, None, window, cx);
        let graph_preview_mode_select =
            create_searchable_select(preview_mode_options(), Some("isolated"), window, cx);
        let graph_quick_add_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar no..."));

        let graph_node_octaves_slider = NumericSliderField::new(
            4.0,
            NumericSliderConfig {
                min: 1.0,
                max: 8.0,
                step: 1.0,
                is_integer: true,
            },
            window,
            cx,
        );
        let graph_node_seed_offset_slider = NumericSliderField::new(
            0.0,
            NumericSliderConfig {
                min: 0.0,
                max: 4096.0,
                step: 1.0,
                is_integer: true,
            },
            window,
            cx,
        );
        let graph_node_param0_slider = NumericSliderField::new(
            0.005,
            NumericSliderConfig {
                min: -4.0,
                max: 4.0,
                step: 0.001,
                is_integer: false,
            },
            window,
            cx,
        );
        let graph_node_param1_slider = NumericSliderField::new(
            2.0,
            NumericSliderConfig {
                min: -4.0,
                max: 4.0,
                step: 0.01,
                is_integer: false,
            },
            window,
            cx,
        );
        let graph_node_param2_slider = NumericSliderField::new(
            0.5,
            NumericSliderConfig {
                min: -4.0,
                max: 4.0,
                step: 0.01,
                is_integer: false,
            },
            window,
            cx,
        );
        let graph_node_param3_slider = NumericSliderField::new(
            0.0,
            NumericSliderConfig {
                min: -4.0,
                max: 4.0,
                step: 0.01,
                is_integer: false,
            },
            window,
            cx,
        );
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
        let struct_fit_inputs: [Entity<InputState>; 5] =
            std::array::from_fn(|_| cx.new(|cx| InputState::new(window, cx)));
        let sim_tick_period_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("500")
                .placeholder("ms")
        });
        let root_focus_handle = cx.focus_handle();

        let script_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar scripts..."));
        let script_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("nome_script"));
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

        let mut subscriptions = vec![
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
            cx.subscribe(
                &manifest_name_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().to_string();
                        if this.project.manifest.name != val {
                            this.project.manifest.name = val;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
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
                    let index = this.selected_block_index;
                    if let Some(blk) = this.project.blocks.get_mut(index)
                        && blk.name != val
                    {
                        let old_name = std::mem::replace(&mut blk.name, val.clone());
                        this.follow_item_rename(FolderCollection::Blocks, index, &old_name, &val);
                        this.mark_project_dirty();
                        this.thumbnails_dirty = true;
                        cx.notify();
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
                if matches!(event, InputEvent::Change)
                    && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    && let Some(blk) = this.project.blocks.get_mut(this.selected_block_index)
                    && let BlockMeshSpec::BuiltinInsetCube { inset } = &mut blk.mesh
                {
                    *inset = v.clamp(0.0, 0.49);
                    this.mark_project_dirty();
                    this.block_preview_dirty = true;
                    cx.notify();
                }
            }),
            cx.subscribe(&block_tags_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let tags: Vec<String> = state
                        .read(cx)
                        .value()
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index)
                        && blk.tags != tags
                    {
                        blk.tags = tags;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&mob_filter_input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(
                &mob_rig_select,
                |this, _, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
                    let SelectEvent::Confirm(Some(choice)) = event else {
                        return;
                    };
                    let rig_name = choice.to_string();
                    this.update_selected_mob_json(|map| {
                        map.insert("rig".to_string(), serde_json::json!(rig_name));
                    });
                    cx.notify();
                },
            ),
            cx.subscribe(&mob_extents_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let parts: Vec<f32> = state
                        .read(cx)
                        .value()
                        .split(',')
                        .filter_map(|p| p.trim().parse::<f32>().ok())
                        .collect();
                    if parts.len() >= 3 {
                        this.update_selected_mob_json(|map| {
                            map.insert(
                                "half_extents".to_string(),
                                serde_json::json!([
                                    parts[0].max(0.05),
                                    parts[1].max(0.05),
                                    parts[2].max(0.05)
                                ]),
                            );
                        });
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&mob_step_up_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(val) = state.read(cx).value().trim().parse::<u8>()
                {
                    this.update_selected_mob_json(|map| {
                        map.insert("max_step_up".to_string(), serde_json::json!(val));
                    });
                    cx.notify();
                }
            }),
            cx.subscribe(&mob_walk_speed_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(val) = state.read(cx).value().trim().parse::<f32>()
                {
                    this.update_selected_mob_json(|map| {
                        map.insert("walk_speed".to_string(), serde_json::json!(val.max(0.0)));
                    });
                    cx.notify();
                }
            }),
            cx.subscribe(&mob_flee_speed_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(val) = state.read(cx).value().trim().parse::<f32>()
                {
                    this.update_selected_mob_json(|map| {
                        map.insert("flee_speed".to_string(), serde_json::json!(val.max(0.0)));
                    });
                    cx.notify();
                }
            }),
            cx.subscribe(&mob_edible_tags_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let tags: Vec<String> = state
                        .read(cx)
                        .value()
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    this.update_selected_mob_json(|map| {
                        map.insert("edible_tags".to_string(), serde_json::json!(tags));
                    });
                    cx.notify();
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
                            "builtin:inset_cube" => {
                                BlockMeshSpec::BuiltinInsetCube { inset: 0.0625 }
                            }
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
                    let index = this.selected_biome_index;
                    if let Some(bio) = this.project.biomes.get_mut(index)
                        && bio.name != val
                    {
                        let old_name = std::mem::replace(&mut bio.name, val.clone());
                        this.follow_item_rename(FolderCollection::Biomes, index, &old_name, &val);
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&folder_name_input, |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.confirm_folder_name(cx),
                InputEvent::Change => {
                    this.folder_name_error = None;
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe(&biome_filter_input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&biome_temp_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    && let Some(b) = this.project.biomes.get_mut(this.selected_biome_index)
                {
                    b.temperature = v.clamp(-1.0, 1.0);
                    this.mark_project_dirty();
                    this.mark_biome_visuals_dirty();
                    cx.notify();
                }
            }),
            cx.subscribe(&biome_hum_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    && let Some(b) = this.project.biomes.get_mut(this.selected_biome_index)
                {
                    b.humidity = v.clamp(-1.0, 1.0);
                    this.mark_project_dirty();
                    this.mark_biome_visuals_dirty();
                    cx.notify();
                }
            }),
            cx.subscribe(
                &biome_base_height_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                        && let Some(b) = this.project.biomes.get_mut(this.selected_biome_index)
                    {
                        b.base_height = v.clamp(1.0, 256.0);
                        this.mark_project_dirty();
                        this.mark_biome_visuals_dirty();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &biome_sub_depth_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<u32>()
                        && let Some(b) = this.project.biomes.get_mut(this.selected_biome_index)
                    {
                        b.subsurface_depth = v.min(64);
                        this.mark_project_dirty();
                        this.mark_biome_visuals_dirty();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(&noise_seed_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(v) = state.read(cx).value().trim().parse::<u32>()
                {
                    this.apply_preview_seed(v);
                    cx.notify();
                }
            }),
            cx.subscribe(&noise_cam_x_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                {
                    this.noise_params.center_x = v;
                    this.mark_biome_visuals_dirty();
                    cx.notify();
                }
            }),
            cx.subscribe(&noise_cam_z_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                {
                    this.noise_params.center_z = v;
                    this.mark_biome_visuals_dirty();
                    cx.notify();
                }
            }),
            cx.subscribe(&noise_scale_input, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                {
                    this.noise_params.scale_blocks_per_pixel = v.clamp(0.25, 32.0);
                    this.noise_dirty = true;
                    cx.notify();
                }
            }),
            cx.subscribe(
                &structure_name_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().to_string();
                        let index = this.selected_structure_list_index();
                        let project = &mut this.project;
                        let current_name = match this.selected_structure {
                            SelectedStructureKind::Static(idx) => project
                                .static_structures
                                .get_mut(idx)
                                .map(|structure| &mut structure.name),
                            SelectedStructureKind::Procedural(idx) => project
                                .procedural_structures
                                .get_mut(idx)
                                .map(|structure| &mut structure.name),
                            SelectedStructureKind::Wfc(idx) => {
                                project.wfc_structures.get_mut(idx).map(|area| &mut area.name)
                            }
                        };
                        if let Some(name) = current_name
                            && *name != val
                        {
                            let old_name = std::mem::replace(name, val.clone());
                            this.follow_item_rename(
                                FolderCollection::Structures,
                                index,
                                &old_name,
                                &val,
                            );
                            this.mark_project_dirty();
                            this.thumbnails_dirty = true;
                            cx.notify();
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
            cx.subscribe(
                &struct_size_x_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<u32>()
                    {
                        this.resize_selected_structure_axis(0, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_size_y_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<u32>()
                    {
                        this.resize_selected_structure_axis(1, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_size_z_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<u32>()
                    {
                        this.resize_selected_structure_axis(2, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_anchor_x_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                    {
                        this.set_selected_structure_anchor_axis(0, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_anchor_y_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                    {
                        this.set_selected_structure_anchor_axis(1, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_anchor_z_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                    {
                        this.set_selected_structure_anchor_axis(2, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_fit_inputs[0],
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                    {
                        this.set_terrain_fit_number(0, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_fit_inputs[1],
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                    {
                        this.set_terrain_fit_number(1, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_fit_inputs[2],
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                    {
                        this.set_terrain_fit_number(2, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_fit_inputs[3],
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                    {
                        this.set_terrain_fit_number(3, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &struct_fit_inputs[4],
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                    {
                        this.set_terrain_fit_number(4, v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &sim_tick_period_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(ms) = state.read(cx).value().trim().parse::<u32>()
                    {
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
                            SelectedStructureKind::Wfc(_) => {}
                        }
                        cx.notify();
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
                            let scripts = &mut this.project.scripts;
                            if let Some(script) = scripts.get_mut(this.selected_script_index)
                                && script.name != val
                            {
                                let old_name = std::mem::replace(&mut script.name, val.clone());
                                this.project.disk_index.rename(
                                    DiskCategory::Script,
                                    this.selected_script_index,
                                    &old_name,
                                    &val,
                                );
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        }
                        ScriptEditorMode::WorldgenSlang => {
                            if let Some(script) = this
                                .project
                                .worldgen_scripts
                                .get_mut(this.selected_worldgen_script_index)
                                && script.name != val
                            {
                                let old_name = std::mem::replace(&mut script.name, val.clone());
                                this.project.disk_index.rename(
                                    DiskCategory::WorldgenScript,
                                    this.selected_worldgen_script_index,
                                    &old_name,
                                    &val,
                                );
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        }
                    }
                }
            }),
            cx.subscribe(
                &script_code_editor,
                |this, state, event: &InputEvent, cx| {
                    if this.suppress_script_editor_sync {
                        return;
                    }
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().to_string();
                        match this.script_editor_mode {
                            ScriptEditorMode::Wasm => {
                                let scripts = &mut this.project.scripts;
                                if let Some(script) = scripts.get_mut(this.selected_script_index)
                                    && script.source != val
                                {
                                    script.source = val;
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            }
                            ScriptEditorMode::WorldgenSlang => {
                                if let Some(script) = this
                                    .project
                                    .worldgen_scripts
                                    .get_mut(this.selected_worldgen_script_index)
                                    && script.source != val
                                {
                                    script.source = val;
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            }
                        }
                    }
                },
            ),
            cx.subscribe(
                &biome_generator_input,
                |this, state, event: &InputEvent, cx| {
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
                },
            ),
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
            cx.subscribe(
                &manifest_wg_terrain_graph_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().trim().to_string();
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        if wg.terrain_graph != val {
                            wg.terrain_graph = val;
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &manifest_wg_erosion_graph_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().trim().to_string();
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        if wg.erosion_graph != val {
                            wg.erosion_graph = val;
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &manifest_wg_temperature_graph_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().trim().to_string();
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        if wg.temperature_graph != val {
                            wg.temperature_graph = val;
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &manifest_wg_humidity_graph_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let val = state.read(cx).value().trim().to_string();
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        if wg.humidity_graph != val {
                            wg.humidity_graph = val;
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &manifest_wg_sea_level_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        if (wg.sea_level - v).abs() > 1e-4 {
                            wg.sea_level = v;
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &manifest_wg_lapse_rate_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        if (wg.lapse_rate - v).abs() > 1e-4 {
                            wg.lapse_rate = v;
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &manifest_wg_height_scale_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        if (wg.height_scale - v).abs() > 1e-4 {
                            wg.height_scale = v.max(1.0);
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &manifest_wg_cliff_slope_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        let wg = this
                            .project
                            .manifest
                            .worldgen
                            .get_or_insert_with(WorldgenConfig::default);
                        if (wg.cliff_slope_threshold - v).abs() > 1e-4 {
                            wg.cliff_slope_threshold = v.max(0.0);
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                },
            ),
            cx.subscribe(
                &biome_ideal_height_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                        && let Some(bio) = this.project.biomes.get_mut(this.selected_biome_index)
                        && (bio.ideal_height - v).abs() > 1e-4
                    {
                        bio.ideal_height = v;
                        this.mark_project_dirty();
                        this.mark_biome_visuals_dirty();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &biome_cave_depth_inputs[0],
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(depth) = state.read(cx).value().trim().parse::<u32>()
                    {
                        this.set_biome_cave_depth(0, depth, cx);
                    }
                },
            ),
            cx.subscribe(
                &biome_cave_depth_inputs[1],
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(depth) = state.read(cx).value().trim().parse::<u32>()
                    {
                        this.set_biome_cave_depth(1, depth, cx);
                    }
                },
            ),
            cx.subscribe(
                &biome_height_weight_input,
                |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                        && let Some(bio) = this.project.biomes.get_mut(this.selected_biome_index)
                        && (bio.height_weight - v).abs() > 1e-4
                    {
                        bio.height_weight = v.max(0.0);
                        this.mark_project_dirty();
                        this.mark_biome_visuals_dirty();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &graph_node_noise_type_select,
                |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    if let SelectEvent::Confirm(Some(val)) = event
                        && let Ok(parsed) = val.parse::<u32>()
                    {
                        this.update_selected_graph_node(|n| n.noise_type = parsed);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &graph_node_sub_op_select,
                |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    if let SelectEvent::Confirm(Some(val)) = event
                        && let Ok(parsed) = val.parse::<u32>()
                    {
                        this.update_selected_graph_node(|n| n.sub_op = parsed);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe(
                &graph_node_subgraph_select,
                |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    let SelectEvent::Confirm(val) = event;
                    let owned = val.clone().filter(|s| !s.is_empty());
                    this.update_selected_graph_node(|n| n.subgraph_id = owned);
                    cx.notify();
                },
            ),
            cx.subscribe(
                &graph_preview_mode_select,
                |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    if let SelectEvent::Confirm(Some(val)) = event {
                        this.graph_preview_world_mode = val == "world";
                        this.graph_chunk_mesh_dirty = true;
                        this.graph_chunk_render_dirty = true;
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_octaves_slider.input,
                window,
                |this, state, event: &InputEvent, window, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        let clamped = v.round().clamp(1.0, 8.0);
                        this.graph_node_octaves_slider.value = clamped;
                        this.graph_node_octaves_slider.slider.update(cx, |s, cx| {
                            s.set_value(
                                clamped.clamp(
                                    this.graph_node_octaves_slider.min,
                                    this.graph_node_octaves_slider.max,
                                ),
                                window,
                                cx,
                            );
                        });
                        this.update_selected_graph_node(|n| n.octaves = clamped as u32);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_seed_offset_slider.input,
                window,
                |this, state, event: &InputEvent, window, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        let clamped = v.round().max(0.0);
                        this.graph_node_seed_offset_slider.value = clamped;
                        this.graph_node_seed_offset_slider
                            .slider
                            .update(cx, |s, cx| {
                                s.set_value(
                                    clamped.clamp(
                                        this.graph_node_seed_offset_slider.min,
                                        this.graph_node_seed_offset_slider.max,
                                    ),
                                    window,
                                    cx,
                                );
                            });
                        this.update_selected_graph_node(|n| n.seed_offset = clamped as u32);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param0_slider.input,
                window,
                |this, state, event: &InputEvent, window, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        this.graph_node_param0_slider.value = v;
                        this.graph_node_param0_slider.slider.update(cx, |s, cx| {
                            s.set_value(
                                v.clamp(
                                    this.graph_node_param0_slider.min,
                                    this.graph_node_param0_slider.max,
                                ),
                                window,
                                cx,
                            );
                        });
                        this.update_selected_graph_node(|n| n.param0 = v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param1_slider.input,
                window,
                |this, state, event: &InputEvent, window, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        this.graph_node_param1_slider.value = v;
                        this.graph_node_param1_slider.slider.update(cx, |s, cx| {
                            s.set_value(
                                v.clamp(
                                    this.graph_node_param1_slider.min,
                                    this.graph_node_param1_slider.max,
                                ),
                                window,
                                cx,
                            );
                        });
                        this.update_selected_graph_node(|n| n.param1 = v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param2_slider.input,
                window,
                |this, state, event: &InputEvent, window, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        this.graph_node_param2_slider.value = v;
                        this.graph_node_param2_slider.slider.update(cx, |s, cx| {
                            s.set_value(
                                v.clamp(
                                    this.graph_node_param2_slider.min,
                                    this.graph_node_param2_slider.max,
                                ),
                                window,
                                cx,
                            );
                        });
                        this.update_selected_graph_node(|n| n.param2 = v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param3_slider.input,
                window,
                |this, state, event: &InputEvent, window, cx| {
                    if this.suppress_graph_inspector_sync {
                        return;
                    }
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                    {
                        this.graph_node_param3_slider.value = v;
                        this.graph_node_param3_slider.slider.update(cx, |s, cx| {
                            s.set_value(
                                v.clamp(
                                    this.graph_node_param3_slider.min,
                                    this.graph_node_param3_slider.max,
                                ),
                                window,
                                cx,
                            );
                        });
                        this.update_selected_graph_node(|n| n.param3 = v);
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_octaves_slider.min_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(0, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_octaves_slider.max_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(0, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_octaves_slider.step_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(0, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_seed_offset_slider.min_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(1, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_seed_offset_slider.max_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(1, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_seed_offset_slider.step_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(1, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param0_slider.min_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(2, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param0_slider.max_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(2, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param0_slider.step_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(2, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param1_slider.min_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(3, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param1_slider.max_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(3, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param1_slider.step_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(3, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param2_slider.min_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(4, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param2_slider.max_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(4, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param2_slider.step_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(4, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param3_slider.min_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(5, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param3_slider.max_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(5, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &graph_node_param3_slider.step_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !this.suppress_graph_inspector_sync && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.rebuild_graph_slider_range(5, window, cx);
                    }
                },
            ),
        ];

        let graph_slider_subscriptions = vec![
            subscribe_graph_slider(&graph_node_octaves_slider.slider, 0, window, cx),
            subscribe_graph_slider(&graph_node_seed_offset_slider.slider, 1, window, cx),
            subscribe_graph_slider(&graph_node_param0_slider.slider, 2, window, cx),
            subscribe_graph_slider(&graph_node_param1_slider.slider, 3, window, cx),
            subscribe_graph_slider(&graph_node_param2_slider.slider, 4, window, cx),
            subscribe_graph_slider(&graph_node_param3_slider.slider, 5, window, cx),
        ];

        let saved_manifest = project.manifest.clone();
        let layout_prefs = load_layout_prefs();
        let structure_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar estruturas (Ctrl+F)"));
        let graph_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar grafos (Ctrl+F)"));
        let biome_color_map_select = create_searchable_select(
            vec![
                SearchableOption::new("topo", "Topográfico"),
                SearchableOption::new("gray", "Escala de cinza"),
            ],
            Some("topo"),
            window,
            cx,
        );
        let biome_generator_select =
            create_searchable_select(Vec::new(), Some(""), window, cx);
        let biome_surface_select = create_searchable_select(Vec::new(), None, window, cx);
        let biome_subsurface_select = create_searchable_select(Vec::new(), None, window, cx);
        let biome_deep_select = create_searchable_select(Vec::new(), None, window, cx);
        let biome_plant_select = create_searchable_select(Vec::new(), None, window, cx);
        let fuel_depleted_select = create_searchable_select(Vec::new(), None, window, cx);
        let block_tint_mask_select = create_searchable_select(Vec::new(), None, window, cx);

        subscriptions.push(cx.subscribe(
            &block_tint_mask_select,
            |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, cx| {
                if let SelectEvent::Confirm(Some(value)) = event
                    && let Some(tint) = this
                        .project
                        .blocks
                        .get_mut(this.selected_block_index)
                        .and_then(|block| block.biome_tint.as_mut())
                {
                    tint.mask = (!value.is_empty()).then(|| value.clone());
                    this.mark_project_dirty();
                    cx.notify();
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &biome_color_map_select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, _, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    this.noise_params.color_map = if value == "gray" {
                        crate::noise_preview::NoiseColorMap::Grayscale
                    } else {
                        crate::noise_preview::NoiseColorMap::Topographic
                    };
                    this.noise_dirty = true;
                    cx.notify();
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &biome_generator_select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, window, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    let idx = this
                        .selected_biome_index
                        .min(this.project.biomes.len().saturating_sub(1));
                    if let Some(biome) = this.project.biomes.get_mut(idx) {
                        biome.generator = if value.is_empty() {
                            None
                        } else {
                            Some(value.clone())
                        };
                        this.biome_generator_input.update(cx, |state, cx| {
                            state.set_value(value.clone(), window, cx);
                        });
                        this.mark_project_dirty();
                        this.mark_biome_visuals_dirty();
                        cx.notify();
                    }
                }
            },
        ));

        for (slot_idx, select_entity) in [
            &biome_surface_select,
            &biome_subsurface_select,
            &biome_deep_select,
            &biome_plant_select,
        ]
        .into_iter()
        .enumerate()
        {
            subscriptions.push(cx.subscribe_in(
                select_entity,
                window,
                move |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, _, cx| {
                    if let SelectEvent::Confirm(Some(value)) = event {
                        let idx = this
                            .selected_biome_index
                            .min(this.project.biomes.len().saturating_sub(1));
                        if let Some(biome) = this.project.biomes.get_mut(idx) {
                            match slot_idx {
                                0 => biome.surface_block = value.clone(),
                                1 => biome.subsurface_block = value.clone(),
                                2 => biome.deep_block = value.clone(),
                                _ => {
                                    biome.plant_block = if value.is_empty() {
                                        None
                                    } else {
                                        Some(value.clone())
                                    };
                                }
                            }
                            this.mark_project_dirty();
                            this.mark_biome_visuals_dirty();
                            cx.notify();
                        }
                    }
                },
            ));
        }

        subscriptions.push(cx.subscribe_in(
            &mob_name_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if !this.suppress_mob_name_sync
                    && matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
                {
                    let raw = state.read(cx).value().to_string();
                    this.rename_selected_mob(&raw, window, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &fuel_depleted_select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, _, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    let idx = this
                        .selected_block_index
                        .min(this.project.blocks.len().saturating_sub(1));
                    if let Some(block) = this.project.blocks.get_mut(idx)
                        && let Some(fuel) = block.fuel.as_mut()
                    {
                        fuel.depleted_block = value.clone();
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }
            },
        ));

        let ecs_component_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar componentes…"));
        let ecs_system_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar sistemas…"));
        let ecs_comp_id_input = cx.new(|cx| InputState::new(window, cx));
        let ecs_comp_struct_input = cx.new(|cx| InputState::new(window, cx));
        let ecs_comp_display_input = cx.new(|cx| InputState::new(window, cx));
        let ecs_comp_category_input = cx.new(|cx| InputState::new(window, cx));
        let component_attach_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::<SearchableOption>::new()), None, window, cx)
        });
        let ecs_unified_code_editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false);
            editor.set_highlighter("rust", cx);
            editor
        });
        let ecs_sys_id_input = cx.new(|cx| InputState::new(window, cx));
        let ecs_sys_fn_input = cx.new(|cx| InputState::new(window, cx));
        let ecs_sys_period_input = cx.new(|cx| InputState::new(window, cx));
        let ecs_source_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar arquivos..."));
        let ecs_source_name_input = cx.new(|cx| InputState::new(window, cx));
        subscriptions.push(cx.subscribe_in(
            &ecs_source_filter_input,
            window,
            |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_source_name_input,
            window,
            |this, entity, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let stem = entity.read(cx).value().trim().to_string();
                    this.rename_selected_shared_source(&stem, cx);
                    this.sync_ecs_unified_editor(window, cx);
                }
                _ => {}
            },
        ));
        let ecs_sys_phase_input = cx.new(|cx| InputState::new(window, cx));
        let ecs_sys_add_col_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::<SearchableOption>::new()), None, window, cx)
        });
        let ecs_sys_msg_read_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::<SearchableOption>::new()), None, window, cx)
        });
        let ecs_sys_msg_write_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::<SearchableOption>::new()), None, window, cx)
        });
        let ecs_sys_route_value_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::<SearchableOption>::new()), None, window, cx)
        });
        let event_bind_system_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::<SearchableOption>::new()), None, window, cx)
        });

        subscriptions.push(cx.subscribe_in(
            &ecs_unified_code_editor,
            window,
            |this, entity, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Change) || this.suppress_ecs_code_sync {
                    return;
                }
                let text = entity.read(cx).value().to_string();
                this.apply_ecs_editor_text_change(text);
                this.mark_project_dirty();
                cx.notify();
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_sys_id_input,
            window,
            |this, entity, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let value = entity.read(cx).value().trim().to_string();
                this.rename_selected_ecs_system(value, cx);
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_sys_fn_input,
            window,
            |this, entity, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let value = entity.read(cx).value().trim().to_string();
                this.rename_selected_ecs_function(value, window, cx);
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_sys_period_input,
            window,
            |this, entity, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                if let Ok(period) = entity.read(cx).value().trim().parse::<u32>()
                    && let Some(sys) = this.project.ecs_systems.get_mut(this.selected_ecs_system_index)
                    && let crate::model::SystemStageSpec::FixedCustomInterval { phase, .. } = sys.stage
                {
                    sys.stage = crate::model::SystemStageSpec::FixedCustomInterval {
                        period: period.max(1),
                        phase,
                    };
                    this.sync_system_init_registration();
                    this.mark_project_dirty();
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_sys_phase_input,
            window,
            |this, entity, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                if let Ok(phase) = entity.read(cx).value().trim().parse::<u32>()
                    && let Some(sys) = this.project.ecs_systems.get_mut(this.selected_ecs_system_index)
                    && let crate::model::SystemStageSpec::FixedCustomInterval { period, .. } = sys.stage
                {
                    sys.stage = crate::model::SystemStageSpec::FixedCustomInterval {
                        period,
                        phase,
                    };
                    this.sync_system_init_registration();
                    this.mark_project_dirty();
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_sys_msg_read_select,
            window,
            |this, _entity, event: &SelectEvent<SearchableVec<SearchableOption>>, window, cx| {
                if let SelectEvent::Confirm(Some(val)) = event
                    && let Some(sys) = this.project.ecs_systems.get_mut(this.selected_ecs_system_index)
                {
                    sys.message_read = if val.is_empty() {
                        None
                    } else {
                        Some(val.clone())
                    };
                    this.ecs_sys_route_kind_index = 0;
                    this.ecs_wasm_stale = true;
                    this.sync_system_init_registration();
                    this.sync_ecs_route_value_select(window, cx);
                    this.mark_project_dirty();
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_sys_msg_write_select,
            window,
            |this, _entity, event: &SelectEvent<SearchableVec<SearchableOption>>, _, cx| {
                if let SelectEvent::Confirm(Some(val)) = event
                    && let Some(sys) = this.project.ecs_systems.get_mut(this.selected_ecs_system_index)
                {
                    sys.message_write = if val.is_empty() {
                        None
                    } else {
                        Some(val.clone())
                    };
                    this.mark_project_dirty();
                    cx.notify();
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &ecs_comp_id_input,
            window,
            |this, entity, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let new_id = entity.read(cx).value().trim().to_string();
                this.rename_selected_ecs_component(new_id, cx);
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_comp_struct_input,
            window,
            |this, entity, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let new_struct = entity.read(cx).value().trim().to_string();
                let Some(current_id) = this.selected_ecs_component_id.clone() else {
                    return;
                };
                if let Some(comp) = this
                    .project
                    .ecs_components
                    .iter_mut()
                    .find(|item| item.id == current_id)
                    && comp.struct_name != new_struct
                {
                    comp.struct_name = new_struct;
                    this.mark_project_dirty();
                    this.revalidate();
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_comp_display_input,
            window,
            |this, entity, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let new_display = entity.read(cx).value().to_string();
                let Some(current_id) = this.selected_ecs_component_id.clone() else {
                    return;
                };
                if let Some(comp) = this
                    .project
                    .ecs_components
                    .iter_mut()
                    .find(|item| item.id == current_id)
                    && comp.display_name != new_display
                {
                    comp.display_name = new_display;
                    this.mark_project_dirty();
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &ecs_comp_category_input,
            window,
            |this, entity, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let new_category = entity.read(cx).value().to_string();
                let Some(current_id) = this.selected_ecs_component_id.clone() else {
                    return;
                };
                if let Some(comp) = this
                    .project
                    .ecs_components
                    .iter_mut()
                    .find(|item| item.id == current_id)
                    && comp.category != new_category
                {
                    comp.category = new_category;
                    this.mark_project_dirty();
                    cx.notify();
                }
            },
        ));

        let vegetation_editor = VegetationEditorState::new(&project, window, cx);
        let ore_editor = OreEditorState::new(&project, window, cx);
        let audio_editor = AudioEditorState::new(&project, window, cx);
        let mob_spawn_editor = MobSpawnEditorState::new(window, cx);
        let texture_animation_editor = TextureAnimationEditorState::new(window, cx);
        let mut app = Self {
            project,
            saved_blocks,
            saved_biomes,
            saved_folders,
            folder_name_input,
            folder_name_error: None,
            item_rename_origin: None,
            saved_static_structures,
            saved_procedural_structures,
            saved_wfc_structures,
            saved_scripts,
            saved_mob_definitions,
            saved_mob_rigs,
            saved_blockbench_models,
            saved_ecs_components,
            saved_ecs_systems,
            vegetation_editor,
            ore_editor,
            audio_editor,
            mob_spawn_editor,
            texture_animation_editor,
            active_tab: StudioTab::Blocks,
            selected_block_index: 0,
            selected_biome_index: 0,
            selected_structure_index: 0,
            selected_structure: SelectedStructureKind::Static(0),
            wfc_editor: WfcEditorState::new(window, cx),
            selected_script_index: 0,
            last_ide_work_root: None,
            last_ide_project_path: None,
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
            close_prompt_open: false,
            unsaved_memory_items: false,
            status_message,
            library_directory: arguments.library_directory,
            validation_issues,
            gl_renderer,
            block_camera: OrbitCamera::for_block(),
            mob_camera: OrbitCamera::for_mob(),
            structure_camera: OrbitCamera::for_structure(initial_struct_size),
            biome_chunk_camera: OrbitCamera::for_biome_chunk_128(),
            biome_chunk_viewport_bounds: Bounds::default(),
            biome_chunk_framed_scene: None,
            block_viewport_cache: ViewportImageCache::default(),
            mob_viewport_cache: ViewportImageCache::default(),
            structure_viewport_cache: ViewportImageCache::default(),
            biome_chunk_cache: ViewportImageCache::default(),
            noise_2d_cache: ViewportImageCache::default(),
            noise_cross_cache: ViewportImageCache::default(),
            texture_thumbnails: BTreeMap::new(),
            block_icons: BTreeMap::new(),
            structure_thumbnails: BTreeMap::new(),
            thumbnails_dirty: true,
            block_preview_dirty: true,
            mob_preview_dirty: true,
            mob_view_mode: 0,
            mob_dock_mode: 1,
            selected_mob_index: 0,
            selected_mob_anim_index: None,
            mob_anim_playing: false,
            mob_anim_loop: true,
            mob_anim_speed_index: 1,
            mob_anim_time: 0.0,
            mob_anim_generation: 0,
            ecs_sub_mode: 0,
            ecs_origin_filter: 0,
            selected_ecs_component_id: initial_ecs_component_id,
            selected_ecs_system_index: 0,
            ecs_component_filter_input,
            ecs_system_filter_input,
            ecs_comp_id_input,
            ecs_comp_struct_input,
            ecs_comp_display_input,
            ecs_comp_category_input,
            ecs_field_inputs: Vec::new(),
            component_attach_select,
            attachment_field_inputs: BTreeMap::new(),
            ecs_unified_code_editor,
            selected_ecs_source: String::new(),
            ecs_active_source: None,
            ecs_ledger: EcsSourceLedger::default(),
            ecs_source_filter_input,
            ecs_source_name_input,
            saved_ecs_scripts,
            suppress_ecs_code_sync: false,
            ecs_compiling: false,
            ecs_wasm_stale: false,
            ecs_last_compile_log: String::new(),
            ecs_sys_id_input,
            ecs_sys_fn_input,
            ecs_sys_period_input,
            ecs_sys_phase_input,
            ecs_sys_add_col_select,
            ecs_sys_msg_read_select,
            ecs_sys_msg_write_select,
            ecs_sys_route_kind_index: 0,
            ecs_sys_route_value_select,
            event_bind_system_select,
            ecs_dynamic_subscriptions: Vec::new(),
            attachment_dynamic_subscriptions: Vec::new(),
            structure_preview_dirty: true,
            structure_preview_slope: false,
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
            manifest_wg_terrain_graph_input,
            manifest_wg_erosion_graph_input,
            manifest_wg_temperature_graph_input,
            manifest_wg_humidity_graph_input,
            manifest_wg_sea_level_input,
            manifest_wg_lapse_rate_input,
            manifest_wg_height_scale_input,
            manifest_wg_cliff_slope_input,
            selected_graph_index: 0,
            selected_graph_node_id: None,
            selected_graph_node_ids: BTreeSet::new(),
            graph_selection_box: None,
            graph_clipboard: None,
            graph_center_view: GraphCenterView::NodeEditor,
            graph_pending_pin: None,
            graph_quick_add_menu: None,
            graph_quick_add_filter_input,
            graph_right_press_pos: None,
            graph_canvas_pan: [0.0, 0.0],
            graph_canvas_zoom: 1.0,
            graph_canvas_bounds: Bounds::default(),
            graph_cursor_canvas_pos: None,
            graph_preview_world_mode: false,
            graph_chunk_camera: OrbitCamera::for_biome_chunk_128(),
            graph_chunk_cache: ViewportImageCache::default(),
            graph_chunk_mesh_dirty: true,
            graph_chunk_render_dirty: true,
            suppress_graph_inspector_sync: false,
            graph_preview_2d_cache: ViewportImageCache::default(),
            graph_preview_cross_cache: ViewportImageCache::default(),
            graph_preview_dirty: true,
            last_graph_preview_stats: None,
            graph_node_noise_type_select,
            graph_node_sub_op_select,
            graph_node_subgraph_select,
            graph_preview_mode_select,
            graph_node_octaves_slider,
            graph_node_seed_offset_slider,
            graph_node_param0_slider,
            graph_node_param1_slider,
            graph_node_param2_slider,
            graph_node_param3_slider,
            graph_slider_subscriptions,
            block_name_input,
            block_filter_input,
            texture_filter_input,
            block_inset_input,
            block_tags_input,
            mob_filter_input,
            mob_name_input,
            suppress_mob_name_sync: false,
            mob_rig_select,
            mob_extents_input,
            mob_step_up_input,
            mob_walk_speed_input,
            mob_flee_speed_input,
            mob_edible_tags_input,
            mesh_select,
            emission_color_picker,
            biome_name_input,
            biome_filter_input,
            biome_temp_input,
            biome_hum_input,
            biome_base_height_input,
            biome_sub_depth_input,
            biome_ideal_height_input,
            biome_cave_depth_inputs,
            biome_height_weight_input,
            biome_generator_input,
            biome_custom_param_inputs: Vec::new(),
            biome_atmosphere_inputs: Vec::new(),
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
            struct_fit_inputs,
            sim_tick_period_input,            script_filter_input,
            script_name_input,
            script_code_editor,
            script_editor_mode: ScriptEditorMode::Wasm,
            selected_worldgen_script_index: 0,
            saved_worldgen_scripts,
            worldgen_validating: false,
            saved_manifest,
            layout_prefs,
            active_popover: None,
            list_context_menu: None,
            structure_filter_input,
            graph_filter_input,
            biome_color_map_select,
            biome_generator_select,
            biome_surface_select,
            biome_subsurface_select,
            biome_deep_select,
            biome_plant_select,
            block_tint_mask_select,
            fuel_depleted_select,
            structures_dock_tab: 0,
            resize_drag_start_pos: 0.0,
            resize_drag_start_size: 0.0,
            _subscriptions: subscriptions,
        };
        app.sync_vegetation_controls(window, cx);
        app.sync_inputs(window, cx);
        app.sync_biome_dynamic_inputs(window, cx);
        app.sync_script_editor(window, cx);
        app.sync_ecs_component_inputs(window, cx);
        app.sync_ecs_system_inputs(window, cx);
        app.split_ecs_sources_on_load();
        app.sync_ecs_unified_editor(window, cx);
        app.sync_active_tab_attachments(window, cx);
        app.watch_window_close(window, cx);
        app
    }

    pub fn sync_script_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suppress_script_editor_sync = true;
        match self.script_editor_mode {
            ScriptEditorMode::Wasm => {
                let scripts = &self.project.scripts;
                if let Some(script) = scripts.get(self.selected_script_index).cloned() {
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

    pub fn discard_worldgen_scripts_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project.worldgen_scripts = self.saved_worldgen_scripts.clone();
        self.selected_worldgen_script_index = self
            .selected_worldgen_script_index
            .min(self.project.worldgen_scripts.len().saturating_sub(1));
        self.sync_script_editor(window, cx);
        self.revalidate();
        self.status_message = "Edicoes de scripts Slang worldgen descartadas".to_string();
        cx.notify();
    }

    pub fn add_new_script(
        &mut self,
        language: ScriptLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_ecs = false;
        let scripts = if is_ecs {
            &mut self.project.ecs_scripts
        } else {
            &mut self.project.scripts
        };
        let mut suffix = scripts.len() + 1;
        let name = loop {
            let candidate = format!("script_{}", suffix);
            if !scripts.iter().any(|s| s.name == candidate) {
                break candidate;
            }
            suffix += 1;
        };
        let source = if is_ecs {
            crate::wasm_compiler::starter_ecs_template(language, &name)
        } else {
            starter_template(language, &name)
        };
        scripts.push(ScriptAsset {
            name: name.clone(),
            language,
            source,
            wasm_bytes: None,
            last_compile_log: String::new(),
            last_compile_ok: None,
        });
        self.selected_script_index = scripts.len().saturating_sub(1);
        self.sync_script_editor(window, cx);
        self.mark_project_dirty();
        self.status_message = format!("Script '{}' ({}) criado", name, language.badge());
        cx.notify();
    }

    pub fn reset_selected_script_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_ecs = false;
        let badge = {
            let scripts = if is_ecs {
                &mut self.project.ecs_scripts
            } else {
                &mut self.project.scripts
            };
            let Some(script) = scripts.get_mut(self.selected_script_index) else {
                return;
            };
            script.source = if is_ecs {
                crate::wasm_compiler::starter_ecs_template(script.language, &script.name)
            } else {
                starter_template(script.language, &script.name)
            };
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
        let work_root = self.last_ide_work_root.clone().or_else(|| {
            self.project
                .source_path
                .as_ref()
                .filter(|path| path.is_dir())
                .cloned()
        });
        if let Some(work_root) = work_root
            && reload_scripts_from_disk(&mut self.project, &work_root).is_ok_and(|n| n > 0)
        {
            self.sync_script_editor(window, cx);
        }
        let is_ecs = false;
        let scripts = if is_ecs {
            &self.project.ecs_scripts
        } else {
            &self.project.scripts
        };
        let Some(script) = scripts.get(self.selected_script_index).cloned() else {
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
                    if is_ecs {
                        crate::wasm_compiler::compile_ecs_script_to_wasm(
                            script.language,
                            &script.name,
                            &script.source,
                        )
                    } else {
                        compile_script_to_wasm(script.language, &script.name, &script.source)
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.script_compiling = false;
                let target_list = if is_ecs {
                    &mut this.project.ecs_scripts
                } else {
                    &mut this.project.scripts
                };
                if let Some(target) = target_list.get_mut(target_index) {
                    target.last_compile_log = compile_result.log.clone();
                    target.last_compile_ok = Some(compile_result.success);
                    if let Some(bytes) = compile_result.wasm_bytes {
                        let byte_count = bytes.len();
                        let target_name = target.name.clone();
                        target.wasm_bytes = Some(bytes);
                        this.mark_project_dirty();
                        this.persist_if_backed(&format!(
                            "Script '{}' compilado ({} bytes .wasm)",
                            target_name, byte_count
                        ));
                    } else {
                        this.status_message = format!("Falha ao compilar '{}'", target.name);
                        this.revalidate();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn current_ide_language_and_target(&self) -> (IdeLanguageProject, Option<String>) {
        match self.script_editor_mode {
            ScriptEditorMode::WorldgenSlang => {
                let target = self
                    .project
                    .worldgen_scripts
                    .get(self.selected_worldgen_script_index)
                    .map(|s| format!("worldgen/{}.slang", s.name));
                (IdeLanguageProject::Slang, target)
            }
            ScriptEditorMode::Wasm => {
                let selected = self.project.scripts.get(self.selected_script_index);
                let lang = match selected.map(|s| s.language) {
                    Some(ScriptLanguage::C) => IdeLanguageProject::C,
                    _ => IdeLanguageProject::Rust,
                };
                let target =
                    selected.map(|s| format!("scripts/{}.{}", s.name, s.language.extension()));
                (lang, target)
            }
        }
    }

    pub fn open_sdk_docs(&mut self, section: SdkDocSection, cx: &mut Context<Self>) {
        let work_root = self
            .last_ide_work_root
            .as_deref()
            .or(self.project.source_path.as_deref());
        match open_sdk_docs_in_browser(work_root, section) {
            Ok(msg) => {
                self.status_message = msg;
            }
            Err(err) => {
                self.status_message = err;
            }
        }
        cx.notify();
    }

    fn contextual_doc_section(&self) -> SdkDocSection {
        match self.active_tab {
            StudioTab::Scripts => match self.script_editor_mode {
                ScriptEditorMode::Wasm => SdkDocSection::Structures,
                ScriptEditorMode::WorldgenSlang => SdkDocSection::Worldgen,
            },
            StudioTab::Structures => SdkDocSection::Structures,
            StudioTab::Ecs => SdkDocSection::Ecs,
            StudioTab::Biomes | StudioTab::WorldgenGraphs => SdkDocSection::Worldgen,
            _ => SdkDocSection::Overview,
        }
    }

    pub fn open_current_script_in_vscode(&mut self, cx: &mut Context<Self>) {
        let (lang, target) = self.current_ide_language_and_target();
        match prepare_language_project(&self.project, lang, target.as_deref()) {
            Ok(prepared) => {
                self.last_ide_work_root = Some(prepared.work_root.clone());
                self.last_ide_project_path = Some(prepared.project_dir.clone());
                match open_in_vscode(&prepared) {
                    Ok(msg) => self.status_message = msg,
                    Err(err) => self.status_message = err,
                }
            }
            Err(err) => self.status_message = err,
        }
        cx.notify();
    }

    pub fn regenerate_current_ide_project(&mut self, cx: &mut Context<Self>) {
        let (lang, target) = self.current_ide_language_and_target();
        match prepare_language_project(&self.project, lang, target.as_deref()) {
            Ok(prepared) => {
                self.last_ide_work_root = Some(prepared.work_root.clone());
                self.last_ide_project_path = Some(prepared.project_dir.clone());
                self.status_message = format!(
                    "Projeto {} atualizado em {}",
                    lang.display_name(),
                    prepared.project_dir.display()
                );
            }
            Err(err) => self.status_message = err,
        }
        cx.notify();
    }

    pub fn reload_scripts_from_disk_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work_root = self
            .last_ide_work_root
            .clone()
            .unwrap_or_else(|| crate::ide_project::resolve_work_root(&self.project));
        match reload_scripts_from_disk(&mut self.project, &work_root) {
            Ok(count) => {
                if count > 0 {
                    self.mark_project_dirty();
                }
                self.sync_script_editor(window, cx);
                self.status_message = format!("Recarregados {} script(s) do disco", count);
            }
            Err(err) => self.status_message = err,
        }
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
            SelectedStructureKind::Procedural(_) | SelectedStructureKind::Wfc(_) => None,
        }
    }

    pub(crate) fn build_sloped_preview_canvas(
        project: &ModProject,
        base: &StaticStructureAsset,
    ) -> StaticStructureAsset {
        use vox_vpack::terrain_fit::TerrainFitMode;
        let base_padding: u32 = 6;
        let new_y = (base.size[1] + base_padding).min(vox_vpack::MAX_STRUCTURE_EXTENT_Y);
        let mut canvas = StaticStructureAsset::default_new(
            base.name.clone(),
            [base.size[0], new_y, base.size[2]],
        );
        canvas.anchor_offset = base.anchor_offset;
        let ground_block = project
            .blocks
            .iter()
            .find(|block| block.solid)
            .map(|block| block.name.clone())
            .unwrap_or_else(|| "core:stone".to_string());
        let foundation_block = base
            .terrain_fit
            .as_ref()
            .and_then(|fit| fit.foundation_block.clone())
            .unwrap_or_else(|| ground_block.clone());
        let fit_mode = base
            .terrain_fit
            .as_ref()
            .map_or(TerrainFitMode::None, |fit| fit.mode);

        for z in 0..base.size[2] {
            for x in 0..base.size[0] {
                let slope_height = ((x as i32) / 2).clamp(0, base_padding as i32) as u32;
                let fill_top = match fit_mode {
                    TerrainFitMode::Level => base_padding,
                    _ => slope_height,
                };
                for y in 0..fill_top.min(new_y) {
                    canvas.set(x as i32, y as i32, z as i32, Some(ground_block.clone()));
                }
                if fit_mode == TerrainFitMode::Foundation {
                    let has_structure_base = base.get(x as i32, 0, z as i32).is_some();
                    if has_structure_base {
                        for y in slope_height..base_padding.min(new_y) {
                            canvas.set(
                                x as i32,
                                y as i32,
                                z as i32,
                                Some(foundation_block.clone()),
                            );
                        }
                    }
                }
            }
        }
        for y in 0..base.size[1] {
            let target_y = y + base_padding;
            if target_y >= new_y {
                break;
            }
            for z in 0..base.size[2] {
                for x in 0..base.size[0] {
                    if let Some(block) = base.get(x as i32, y as i32, z as i32) {
                        canvas.set(
                            x as i32,
                            target_y as i32,
                            z as i32,
                            Some(block.to_string()),
                        );
                    }
                }
            }
        }
        canvas
    }

    pub fn ensure_sim_canvas(&mut self) -> Option<&mut StaticStructureAsset> {
        if self.sim_canvas.is_none() {
            self.sim_canvas = match self.selected_structure {
                SelectedStructureKind::Static(idx) => {
                    self.project.static_structures.get(idx).cloned()
                }
                SelectedStructureKind::Procedural(idx) => self
                    .project
                    .procedural_structures
                    .get(idx)
                    .map(|proc_struct| {
                        let mut canvas = StaticStructureAsset::default_new(
                            proc_struct.name.clone(),
                            proc_struct.max_extents,
                        );
                        canvas.anchor_offset = proc_struct.anchor_offset;
                        canvas.handler = Some(proc_struct.handler.clone());
                        canvas
                    }),
                SelectedStructureKind::Wfc(_) => None,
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

    pub(crate) fn add_block_from_preset(
        &mut self,
        kind: BlockPresetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let block = build_block_preset(&self.project, kind, None);
        let name = block.name.clone();
        self.project.blocks.push(block);
        self.selected_block_index = self.project.blocks.len() - 1;
        self.active_texture_slot = 0;
        self.mark_project_dirty();
        self.block_preview_dirty = true;
        self.thumbnails_dirty = true;
        self.sync_block_controls(window, cx);
        self.sync_active_tab_attachments(window, cx);
        self.status_message = format!("Bloco '{}' criado a partir de preset", name);
        cx.notify();
    }

    pub(crate) fn add_mob_from_preset(
        &mut self,
        kind: MobPresetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (key, definition) = build_mob_preset(&self.project, kind);
        self.project
            .mob_definitions
            .insert(key.clone(), definition);
        let keys = sorted_mob_keys(&self.project);
        self.selected_mob_index = keys.iter().position(|candidate| candidate == &key).unwrap_or(0);
        self.mark_project_dirty();
        self.mob_preview_dirty = true;
        self.sync_mob_controls(window, cx);
        self.sync_active_tab_attachments(window, cx);
        self.mob_name_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        self.status_message = format!("Mob '{}' criado a partir de preset", key);
        cx.notify();
    }

    pub(crate) fn add_structure_from_preset(
        &mut self,
        kind: StructurePresetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            StructurePresetKind::StaticTree => {
                let tree = build_static_tree_preset(&self.project);
                let name = tree.name.clone();
                self.project.static_structures.push(tree);
                let index = self.project.static_structures.len() - 1;
                self.mark_project_dirty();
                self.thumbnails_dirty = true;
                self.select_static_structure(index, window, cx);
                self.status_message = format!("Árvore estática '{}' criada", name);
                cx.notify();
            }
            StructurePresetKind::ProceduralTree => {
                let tree = build_procedural_tree_preset(&self.project);
                let name = tree.name.clone();
                self.project.procedural_structures.push(tree);
                let index = self.project.procedural_structures.len() - 1;
                self.mark_project_dirty();
                self.select_procedural_structure(index, window, cx);
                self.status_message = format!("Árvore procedural '{}' criada", name);
                cx.notify();
            }
            StructurePresetKind::TreeWithSaplingKit => {
                let tree = build_static_tree_preset(&self.project);
                let tree_name = tree.name.clone();
                let qualified_tree = format!("{}:{}", self.project.manifest.id, tree_name);
                self.project.static_structures.push(tree);
                let index = self.project.static_structures.len() - 1;
                let sapling = build_block_preset(
                    &self.project,
                    BlockPresetKind::TreeSapling,
                    Some(&qualified_tree),
                );
                let sapling_name = sapling.name.clone();
                self.project.blocks.push(sapling);
                self.mark_project_dirty();
                self.thumbnails_dirty = true;
                self.select_static_structure(index, window, cx);
                self.status_message = format!(
                    "Kit criado: árvore '{}' + muda '{}' vinculada",
                    tree_name, sapling_name
                );
                cx.notify();
            }
            StructurePresetKind::StaticEmpty => {
                let name = next_unique_name("estrutura", |candidate| {
                    self.project
                        .static_structures
                        .iter()
                        .any(|structure| structure.name == candidate)
                });
                self.project
                    .static_structures
                    .push(StaticStructureAsset::default_new(name.clone(), [8, 8, 8]));
                let index = self.project.static_structures.len() - 1;
                self.mark_project_dirty();
                self.select_static_structure(index, window, cx);
                self.status_message = format!("Estrutura estática '{}' criada", name);
                cx.notify();
            }
            StructurePresetKind::ProceduralEmpty => {
                self.add_new_procedural_structure(window, cx);
            }
            StructurePresetKind::WfcArea => self.add_wfc_area_from_preset(window, cx),
        }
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

    pub fn resolve_selected_structure_wasm(&mut self) -> Result<(Vec<u8>, SimRunContext), String> {
        let table = build_block_table(&self.project);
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
                    block_ids,
                };
                let handler = if structure.handler.trim().is_empty() {
                    None
                } else {
                    Some(structure.handler.clone())
                };
                (handler, ctx)
            }
            SelectedStructureKind::Wfc(_) => {
                return Err("Áreas WFC não executam scripts na prévia".to_string());
            }
        };

        let handler_name =
            handler_opt.ok_or_else(|| "Estrutura nao possui script Wasm associado".to_string())?;
        let script_idx = self
            .find_script_index_by_handler(&handler_name)
            .ok_or_else(|| format!("Script '{}' nao encontrado no projeto", handler_name))?;

        if self.project.scripts[script_idx].wasm_bytes.is_none() {
            let script = self.project.scripts[script_idx].clone();
            if script.source.trim().is_empty() {
                return Err(format!(
                    "Script '{}' sem codigo fonte nem .wasm",
                    script.name
                ));
            }
            let compiled = compile_script_to_wasm(script.language, &script.name, &script.source);
            self.project.scripts[script_idx].last_compile_log = compiled.log.clone();
            self.project.scripts[script_idx].last_compile_ok = Some(compiled.success);
            if let Some(bytes) = compiled.wasm_bytes {
                self.project.scripts[script_idx].wasm_bytes = Some(bytes);
            } else {
                return Err(format!(
                    "Falha ao compilar '{}': {}",
                    script.name, compiled.log
                ));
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

    pub fn resolve_selected_structure_ecs_context(
        &mut self,
    ) -> Result<(Vec<Vec<u8>>, SimEcsContext), String> {
        let block_table = build_block_table(&self.project);
        let structure_table = build_structure_table(&self.project);
        let mut local_voxels = HashMap::new();
        if let Some(canvas) = self.active_structure_canvas() {
            for y in 0..canvas.size[1] as i32 {
                for z in 0..canvas.size[2] as i32 {
                    for x in 0..canvas.size[0] as i32 {
                        if let Some(block_name) = canvas.get(x, y, z) {
                            let block_id = block_table.id_for_name(block_name);
                            if block_id != 0 {
                                local_voxels.insert([x, y, z], block_id);
                            }
                        }
                    }
                }
            }
        }
        let (structure_name, anchor) = match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                let structure = self
                    .project
                    .static_structures
                    .get(idx)
                    .ok_or_else(|| "Nenhuma estrutura estática selecionada".to_string())?;
                (
                    structure.name.clone(),
                    [
                        -structure.anchor_offset[0],
                        -structure.anchor_offset[1],
                        -structure.anchor_offset[2],
                    ],
                )
            }
            SelectedStructureKind::Procedural(idx) => {
                let structure = self
                    .project
                    .procedural_structures
                    .get(idx)
                    .ok_or_else(|| "Nenhuma estrutura dinâmica selecionada".to_string())?;
                (
                    structure.name.clone(),
                    [
                        (structure.max_extents[0] as i32) / 2,
                        0,
                        (structure.max_extents[2] as i32) / 2,
                    ],
                )
            }
            SelectedStructureKind::Wfc(_) => {
                return Err("Áreas WFC não executam scripts na prévia".to_string());
            }
        };
        let structure_id = structure_table.id_for_name(&structure_name);
        let block_ids = block_table
            .entries()
            .iter()
            .map(|(k, &v)| (k.clone(), u32::from(v)))
            .collect();
        let structure_ids = structure_table.entries().clone();

        let target_indices: Vec<usize> = if let Some(idx) = self
            .project
            .ecs_scripts
            .iter()
            .position(|script| script.name == structure_name)
        {
            vec![idx]
        } else {
            (0..self.project.ecs_scripts.len())
                .filter(|index| !self.project.ecs_scripts[*index].name.contains('/'))
                .collect()
        };

        let mut modules = Vec::new();
        for idx in target_indices {
            if self.project.ecs_scripts[idx].wasm_bytes.is_none() {
                let script = self.project.ecs_scripts[idx].clone();
                if !script.source.trim().is_empty() {
                    let sources = ecs_module_sources(&self.project);
                    let compiled = if script.language == ScriptLanguage::Rust
                        && script.name == self.project.manifest.id
                    {
                        compile_unified_mod_ecs_to_wasm(
                            &resolve_work_root(&self.project),
                            &script.name,
                            &sources,
                        )
                    } else {
                        compile_ecs_script_to_wasm(script.language, &script.name, &script.source)
                    };
                    self.project.ecs_scripts[idx].last_compile_log = compiled.log.clone();
                    self.project.ecs_scripts[idx].last_compile_ok = Some(compiled.success);
                    if let Some(bytes) = compiled.wasm_bytes {
                        self.project.ecs_scripts[idx].wasm_bytes = Some(bytes);
                    }
                }
            }
            if let Some(bytes) = self.project.ecs_scripts[idx].wasm_bytes.clone() {
                modules.push(bytes);
            }
        }
        if modules.is_empty() {
            return Err("Nenhum módulo ECS compilado disponível para simulação".to_string());
        }
        let initial_entities = crate::wasm_simulator::build_sim_prefab_entities(
            &self.project,
            &local_voxels,
            &block_table,
            &structure_table,
            structure_id,
            anchor,
            0,
            self.sim_tick_count,
            &std::collections::BTreeMap::new(),
            &modules,
        );
        Ok((
            modules,
            SimEcsContext {
                structure_id,
                anchor,
                rotation_yaw: 0,
                tick: self.sim_tick_count as u64,
                seed: self.sim_seed as u64,
                local_voxels,
                block_ids,
                block_tags: std::collections::HashMap::new(),
                structure_ids,
                initial_entities,
            },
        ))
    }

    pub fn trigger_sim_on_load(&mut self, cx: &mut Context<Self>) {
        let (modules, context) = match self.resolve_selected_structure_ecs_context() {
            Ok(pair) => pair,
            Err(err) => {
                self.push_sim_log(format!("on_spawn: {}", err));
                self.status_message = err;
                cx.notify();
                return;
            }
        };
        let payload = vox_mod_abi::StructureLifecycleMessage {
            structure_id: context.structure_id,
            instance_index: 0,
            instance_generation: 1,
            rotation_yaw: context.rotation_yaw,
            anchor_x: context.anchor[0],
            anchor_y: context.anchor[1],
            anchor_z: context.anchor[2],
            reserved: 0,
        };
        let _ = self.ensure_sim_canvas();
        let Some(simulator) = self.wasm_simulator.as_ref() else {
            return;
        };
        let table = build_block_table(&self.project);
        let mut total_applied = 0usize;
        let mut all_logs = Vec::new();
        for wasm_bytes in &modules {
            match simulator.run_ecs_messages(
                wasm_bytes,
                context.clone(),
                &[(
                    vox_mod_abi::MESSAGE_STRUCTURE_SPAWNED,
                    bytemuck::bytes_of(&payload).to_vec(),
                )],
            ) {
                Ok(output) => {
                    if let Some(canvas) = self.sim_canvas.as_mut() {
                        total_applied +=
                            apply_mutations_to_canvas(canvas, &output.world_mutations, &table);
                    }
                    all_logs.extend(output.logs);
                }
                Err(err) => all_logs.push(format!("on_spawn ERRO: {}", err)),
            }
        }
        for log in all_logs {
            self.push_sim_log(log);
        }
        self.push_sim_log(format!("on_spawn: {} mutação(ões) aplicadas", total_applied));
        self.status_message = format!("on_spawn executado ({} mutações)", total_applied);
        self.structure_preview_dirty = true;
        cx.notify();
    }

    pub fn trigger_sim_tick_once(&mut self, cx: &mut Context<Self>) {
        let (modules, context) = match self.resolve_selected_structure_ecs_context() {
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
        let _ = self.ensure_sim_canvas();
        let Some(simulator) = self.wasm_simulator.as_ref() else {
            return;
        };
        let table = build_block_table(&self.project);
        let mut total_applied = 0usize;
        let mut all_logs = Vec::new();
        for wasm_bytes in &modules {
            match simulator.run_ecs_tick(wasm_bytes, context.clone()) {
                Ok(output) => {
                    if let Some(canvas) = self.sim_canvas.as_mut() {
                        total_applied +=
                            apply_mutations_to_canvas(canvas, &output.world_mutations, &table);
                    }
                    all_logs.extend(output.logs);
                }
                Err(err) => {
                    self.sim_tick_playing = false;
                    self.sim_tick_generation += 1;
                    all_logs.push(format!("on_tick ERRO: {}", err));
                    self.status_message = format!("Erro on_tick: {}", err);
                }
            }
        }
        self.sim_tick_count += 1;
        for log in all_logs {
            self.push_sim_log(log);
        }
        if total_applied > 0 {
            self.push_sim_log(format!(
                "tick #{}: {} mutação(ões)",
                self.sim_tick_count, total_applied
            ));
            self.structure_preview_dirty = true;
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
                SelectedStructureKind::Wfc(_) => self.refresh_wfc_preview(cx),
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
            SelectedStructureKind::Procedural(_) | SelectedStructureKind::Wfc(_) => {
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

    pub fn open_or_create_ecs_script_for_selected_structure(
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
                .map(|s| s.name.clone())
                .unwrap_or_else(|| "estrutura_ecs".to_string()),
            SelectedStructureKind::Procedural(idx) => self
                .project
                .procedural_structures
                .get(idx)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "estrutura_ecs".to_string()),
            SelectedStructureKind::Wfc(_) => return,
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
        let script_name = if sanitized.is_empty() {
            "estrutura_ecs".to_string()
        } else {
            sanitized
        };

        let script_exists = self
            .project
            .ecs_scripts
            .iter()
            .any(|script| script.name == script_name || script.name == raw_name);
        if !script_exists {
            let source = starter_ecs_template(language, &script_name);
            self.project.ecs_scripts.push(ScriptAsset {
                name: script_name.clone(),
                language,
                source,
                wasm_bytes: None,
                last_compile_log: String::new(),
                last_compile_ok: None,
            });
            self.mark_project_dirty();
        }

        self.active_tab = StudioTab::Ecs;
        self.ecs_sub_mode = 1;
        self.sync_ecs_system_inputs(window, cx);
        self.sync_ecs_unified_editor(window, cx);
        self.status_message = format!("Sistemas ECS abertos para '{}'", script_name);
        cx.notify();
    }

    pub fn link_selected_script_to_procedural_structure(&mut self, cx: &mut Context<Self>) {
        let Some(script) = self
            .project
            .scripts
            .get(self.selected_script_index)
            .cloned()
        else {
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

    pub(crate) fn set_preview_seed(
        &mut self,
        seed: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_preview_seed(seed);
        self.noise_seed_input.update(cx, |state, cx| {
            state.set_value(seed.to_string(), window, cx)
        });
        cx.notify();
    }

    pub(crate) fn update_biome_chunk_viewport(&mut self, bounds: Bounds<Pixels>) -> bool {
        let previous = std::mem::replace(&mut self.biome_chunk_viewport_bounds, bounds);
        let resized = previous.size != bounds.size;
        if resized {
            self.biome_chunk_render_dirty = true;
        }
        if previous.size == Size::default() {
            self.reset_biome_chunk_camera();
        }
        resized
    }

    pub(crate) fn reset_biome_chunk_camera(&mut self) {
        let frame = self
            .gl_renderer
            .as_ref()
            .map(GlSceneRenderer::biome_chunk_frame)
            .unwrap_or_default();
        let size = self.biome_chunk_viewport_bounds.size;
        let aspect = f32::from(size.width).max(1.0) / f32::from(size.height).max(1.0);
        self.biome_chunk_camera = OrbitCamera::for_biome_chunk(frame, aspect);
        self.biome_chunk_render_dirty = true;
    }

    pub fn revalidate(&mut self) {
        self.validation_issues = validate_project(&self.project);
        self.vegetation_editor.map.invalidate();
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

    pub fn discard_biomes_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project.biomes = self.saved_biomes.clone();
        self.selected_biome_index = self
            .selected_biome_index
            .min(self.project.biomes.len().saturating_sub(1));
        self.mark_biome_visuals_dirty();
        self.sync_inputs(window, cx);
        self.sync_biome_dynamic_inputs(window, cx);
        self.sync_script_editor(window, cx);
        self.sync_ecs_component_inputs(window, cx);
        self.sync_ecs_system_inputs(window, cx);
        self.sync_ecs_unified_editor(window, cx);
        self.sync_active_tab_attachments(window, cx);
        self.revalidate();
        self.status_message = "Edicoes de biomas descartadas".to_string();
    }

    pub fn discard_structures_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.gameplay_mode {
            self.disable_gameplay_mode(cx);
        }
        self.sim_pause_ticks(cx);
        self.sim_canvas = None;
        self.project.static_structures = self.saved_static_structures.clone();
        self.project.procedural_structures = self.saved_procedural_structures.clone();
        self.project.wfc_structures = self.saved_wfc_structures.clone();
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
            let conflicts = self.pull_external_ecs_edits();
            let result = if path.is_dir() {
                save_mod_directory(&mut self.project, &path)
            } else if path.extension().and_then(|s| s.to_str()) == Some("vmod") {
                export_vmod_file(&self.project, &path)
            } else {
                Ok(())
            };
            let wrote = path.is_dir()
                || path.extension().and_then(|s| s.to_str()) == Some("vmod");
            match result {
                Ok(()) => {
                    if wrote {
                        self.sync_all_saved_snapshots();
                    }
                    if path.is_dir() {
                        self.record_ecs_sources_written();
                    }
                    self.status_message = format!(
                        "{} ({}){}",
                        base_message,
                        path.display(),
                        replaced_on_disk_note(&conflicts)
                    );
                }
                Err(err) => {
                    self.status_message = format!("Erro ao gravar em disco: {err}");
                }
            }
        } else {
            self.status_message = format!(
                "{} na memoria (use Salvar Pasta ou Exportar .vmod)",
                base_message
            );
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
            SelectedStructureKind::Wfc(_) => {}
        }
    }

    pub(crate) fn set_terrain_fit_number(&mut self, field: usize, value: i32) {
        use vox_vpack::terrain_fit::{
            MAX_ROAD_MAX_SLOPE, MAX_ROAD_WIDTH, MAX_TERRAIN_FIT_CUT, MAX_TERRAIN_FIT_FILL,
            MAX_TERRAIN_FIT_MARGIN,
        };
        let apply_fit = |fit: &mut Option<vox_vpack::terrain_fit::TerrainFitSpec>| {
            let Some(spec) = fit.as_mut() else {
                return false;
            };
            match field {
                0 => spec.max_fill = value.clamp(0, MAX_TERRAIN_FIT_FILL),
                1 => spec.max_cut = value.clamp(0, MAX_TERRAIN_FIT_CUT),
                2 => spec.margin = value.clamp(0, MAX_TERRAIN_FIT_MARGIN),
                _ => return false,
            }
            true
        };
        let changed = match self.selected_structure {
            SelectedStructureKind::Static(idx) => self
                .project
                .static_structures
                .get_mut(idx)
                .is_some_and(|s| apply_fit(&mut s.terrain_fit)),
            SelectedStructureKind::Procedural(idx) => self
                .project
                .procedural_structures
                .get_mut(idx)
                .is_some_and(|p| apply_fit(&mut p.terrain_fit)),
            SelectedStructureKind::Wfc(idx) => {
                let Some(area) = self.project.wfc_structures.get_mut(idx) else {
                    return;
                };
                if field >= 3 {
                    match area.roads.as_mut() {
                        Some(roads) if field == 3 => {
                            roads.width = value.clamp(1, MAX_ROAD_WIDTH as i32) as u32;
                            true
                        }
                        Some(roads) => {
                            roads.max_slope = value.clamp(1, MAX_ROAD_MAX_SLOPE as i32) as u32;
                            true
                        }
                        None => false,
                    }
                } else {
                    apply_fit(&mut area.terrain_fit)
                }
            }
        };
        if changed {
            self.mark_project_dirty();
            self.structure_preview_dirty = true;
        }
    }

    fn set_selected_structure_anchor_axis(&mut self, axis: usize, value: i32) {
        match self.selected_structure {
            SelectedStructureKind::Static(idx) => {
                if let Some(s) = self.project.static_structures.get_mut(idx)
                    && s.anchor_offset[axis] != value
                {
                    s.anchor_offset[axis] = value;
                    this_dirty_struct(&mut self.project, &mut self.structure_preview_dirty);
                    self.revalidate();
                }
            }
            SelectedStructureKind::Procedural(idx) => {
                if let Some(p) = self.project.procedural_structures.get_mut(idx)
                    && p.anchor_offset[axis] != value
                {
                    p.anchor_offset[axis] = value;
                    this_dirty_struct(&mut self.project, &mut self.structure_preview_dirty);
                    self.revalidate();
                }
            }
            SelectedStructureKind::Wfc(_) => {}
        }
    }

    pub fn refresh_mesh_select_items(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = build_mesh_select_items(&self.project);
        self.mesh_select.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(items), window, cx)
        });
        self.sync_block_controls(window, cx);
    }

    pub fn mob_anim_speed(&self) -> f32 {
        match self.mob_anim_speed_index {
            0 => 0.5,
            2 => 2.0,
            _ => 1.0,
        }
    }

    pub fn mob_anim_toggle_play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mob_anim_playing {
            self.mob_anim_playing = false;
            self.mob_anim_generation = self.mob_anim_generation.wrapping_add(1);
            cx.notify();
            return;
        }
        let mob_keys = sorted_mob_keys(&self.project);
        let Some(sel_key) = mob_keys
            .get(self.selected_mob_index.min(mob_keys.len().saturating_sub(1)))
            .cloned()
        else {
            return;
        };
        let (doc, _, _) = parse_mob_rig_for_key(&self.project, &sel_key);
        let Some(rig) = doc else {
            return;
        };
        if rig.animations.is_empty() {
            return;
        }
        if self.selected_mob_anim_index.is_none() {
            self.selected_mob_anim_index = Some(0);
            self.mob_anim_time = 0.0;
        }
        self.mob_anim_playing = true;
        self.mob_anim_generation = self.mob_anim_generation.wrapping_add(1);
        let my_generation = self.mob_anim_generation;
        self.mob_preview_dirty = true;
        cx.notify();

        let background = cx.background_executor().clone();
        let mut last_frame = Instant::now();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                background.timer(Duration::from_millis(16)).await;
                let elapsed_seconds = last_frame.elapsed().as_secs_f32();
                last_frame = Instant::now();
                let keep_going = this
                    .update_in(cx, |this, _, cx| {
                        if !this.mob_anim_playing
                            || this.mob_anim_generation != my_generation
                            || this.active_tab != StudioTab::Mobs
                        {
                            this.mob_anim_playing = false;
                            return false;
                        }
                        let keys = sorted_mob_keys(&this.project);
                        let mob_key = keys
                            .get(this.selected_mob_index.min(keys.len().saturating_sub(1)))
                            .cloned()
                            .unwrap_or_default();
                        let (duration, markers) = parse_mob_rig_for_key(&this.project, &mob_key)
                            .0
                            .and_then(|mut rig| {
                                let index = this.selected_mob_anim_index?;
                                (index < rig.animations.len())
                                    .then(|| rig.animations.swap_remove(index))
                            })
                            .map_or((0.0, Vec::new()), |clip| (clip.duration, clip.audio_markers));
                        let previous_time = this.mob_anim_time;
                        let dt = elapsed_seconds * this.mob_anim_speed();
                        this.mob_anim_time += dt;
                        if duration > 1e-5 && this.mob_anim_time >= duration {
                            if this.mob_anim_loop {
                                this.mob_anim_time %= duration;
                            } else {
                                this.mob_anim_time = duration;
                                this.mob_anim_playing = false;
                            }
                        }
                        this.play_crossed_markers(
                            &mob_key,
                            &markers,
                            [previous_time, this.mob_anim_time],
                            cx,
                        );
                        this.mob_preview_dirty = true;
                        cx.notify();
                        this.mob_anim_playing && this.mob_anim_generation == my_generation
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn mob_anim_stop(&mut self, cx: &mut Context<Self>) {
        self.mob_anim_playing = false;
        self.mob_anim_generation = self.mob_anim_generation.wrapping_add(1);
        self.mob_anim_time = 0.0;
        self.mob_preview_dirty = true;
        cx.notify();
    }

    pub fn mob_anim_select(&mut self, anim_index: Option<usize>, cx: &mut Context<Self>) {
        self.selected_mob_anim_index = anim_index;
        self.mob_anim_time = 0.0;
        self.mob_preview_dirty = true;
        cx.notify();
    }

    pub fn refresh_mob_rig_select_items(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = build_mob_rig_select_items(&self.project);
        self.mob_rig_select.update(cx, |s, cx| {
            s.set_items(SearchableVec::new(items), window, cx)
        });
        self.sync_mob_controls(window, cx);
    }

    pub fn sync_mob_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_mob_spawn_controls(window, cx);
        let keys = sorted_mob_keys(&self.project);
        let Some(key) = keys
            .get(self.selected_mob_index.min(keys.len().saturating_sub(1)))
            .cloned()
        else {
            self.suppress_mob_name_sync = true;
            self.mob_name_input
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.suppress_mob_name_sync = false;
            return;
        };
        self.suppress_mob_name_sync = true;
        self.mob_name_input
            .update(cx, |s, cx| s.set_value(key.clone(), window, cx));
        self.suppress_mob_name_sync = false;
        let Some(raw) = self.project.mob_definitions.get(&key).cloned() else {
            return;
        };
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(rig) = value.get("rig").and_then(serde_json::Value::as_str) {
                let short = rig.split(':').next_back().unwrap_or(rig);
                let rig_val: SharedString = short.to_string().into();
                self.mob_rig_select
                    .update(cx, |s, cx| s.set_selected_value(&rig_val, window, cx));
            }
            if let Some(arr) = value
                .get("half_extents")
                .and_then(serde_json::Value::as_array)
                && arr.len() >= 3
            {
                let text = format!(
                    "{:.2}, {:.2}, {:.2}",
                    arr[0].as_f64().unwrap_or(0.45),
                    arr[1].as_f64().unwrap_or(0.55),
                    arr[2].as_f64().unwrap_or(0.45),
                );
                self.mob_extents_input
                    .update(cx, |s, cx| s.set_value(text, window, cx));
            }
            if let Some(step) = value.get("max_step_up").and_then(serde_json::Value::as_u64) {
                self.mob_step_up_input
                    .update(cx, |s, cx| s.set_value(step.to_string(), window, cx));
            }
            if let Some(ws) = value.get("walk_speed").and_then(serde_json::Value::as_f64) {
                self.mob_walk_speed_input
                    .update(cx, |s, cx| s.set_value(format!("{ws:.2}"), window, cx));
            }
            if let Some(fs) = value.get("flee_speed").and_then(serde_json::Value::as_f64) {
                self.mob_flee_speed_input
                    .update(cx, |s, cx| s.set_value(format!("{fs:.2}"), window, cx));
            }
            if let Some(tags) = value
                .get("edible_tags")
                .and_then(serde_json::Value::as_array)
            {
                let joined: String = tags
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ");
                self.mob_edible_tags_input
                    .update(cx, |s, cx| s.set_value(joined, window, cx));
            }
        }
    }

    pub fn rename_selected_mob(
        &mut self,
        raw_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_key = sanitize_mob_key(raw_name);
        let keys = sorted_mob_keys(&self.project);
        let Some(old_key) = keys
            .get(self.selected_mob_index.min(keys.len().saturating_sub(1)))
            .cloned()
        else {
            return;
        };
        if new_key.is_empty() || new_key == old_key {
            self.sync_mob_controls(window, cx);
            cx.notify();
            return;
        }
        if self.project.mob_definitions.contains_key(&new_key) {
            self.status_message = format!("Já existe um mob chamado '{new_key}'");
            self.sync_mob_controls(window, cx);
            cx.notify();
            return;
        }
        let Some(raw) = self.project.mob_definitions.remove(&old_key) else {
            return;
        };
        let mut obj = serde_json::from_str::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        obj.insert("name".to_string(), serde_json::Value::String(new_key.clone()));
        let serialized = serde_json::to_string_pretty(&serde_json::Value::Object(obj))
            .unwrap_or(raw);
        self.project.mob_definitions.insert(new_key.clone(), serialized);
        self.item_rename_origin = None;
        self.follow_item_rename(
            FolderCollection::Mobs,
            self.selected_mob_index,
            &old_key,
            &new_key,
        );
        self.item_rename_origin = None;
        let updated_keys = sorted_mob_keys(&self.project);
        self.selected_mob_index = updated_keys
            .iter()
            .position(|k| k == &new_key)
            .unwrap_or(0);
        self.mark_project_dirty();
        self.mob_preview_dirty = true;
        self.sync_mob_controls(window, cx);
        self.sync_active_tab_attachments(window, cx);
        self.status_message = format!("Mob renomeado para '{new_key}'");
        cx.notify();
    }

    pub(crate) fn update_selected_mob_json(
        &mut self,
        mutator: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
    ) {
        let keys = sorted_mob_keys(&self.project);
        let Some(key) = keys
            .get(self.selected_mob_index.min(keys.len().saturating_sub(1)))
            .cloned()
        else {
            return;
        };
        let raw = self
            .project
            .mob_definitions
            .get(&key)
            .cloned()
            .unwrap_or_else(|| "{}".to_string());
        let mut obj = serde_json::from_str::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        mutator(&mut obj);
        if let Ok(serialized) = serde_json::to_string_pretty(&serde_json::Value::Object(obj)) {
            self.project.mob_definitions.insert(key, serialized);
            self.mark_project_dirty();
            self.mob_preview_dirty = true;
        }
    }

    pub fn sync_block_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(blk) = self.project.blocks.get(self.selected_block_index).cloned() {
            self.block_name_input
                .update(cx, |s, cx| s.set_value(blk.name.clone(), window, cx));
            let tags_text = blk.tags.join(", ");
            self.block_tags_input
                .update(cx, |s, cx| s.set_value(tags_text, window, cx));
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
            let slot_count = blk.texture.slots().len();
            if self.active_texture_slot >= slot_count {
                self.active_texture_slot = 0;
            }
        }
        self.sync_texture_animation_controls(window, cx);
        self.sync_block_choice_selects(window, cx);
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
        let wg_cfg = self.project.manifest.worldgen.clone().unwrap_or_default();
        self.manifest_wg_pipeline_input
            .update(cx, |s, cx| s.set_value(wg_pipeline, window, cx));
        self.manifest_wg_default_gen_input
            .update(cx, |s, cx| s.set_value(wg_default_gen, window, cx));
        self.manifest_wg_terrain_graph_input
            .update(cx, |s, cx| s.set_value(wg_cfg.terrain_graph, window, cx));
        self.manifest_wg_erosion_graph_input
            .update(cx, |s, cx| s.set_value(wg_cfg.erosion_graph, window, cx));
        self.manifest_wg_temperature_graph_input
            .update(cx, |s, cx| s.set_value(wg_cfg.temperature_graph, window, cx));
        self.manifest_wg_humidity_graph_input
            .update(cx, |s, cx| s.set_value(wg_cfg.humidity_graph, window, cx));
        self.manifest_wg_sea_level_input.update(cx, |s, cx| {
            s.set_value(format!("{:.1}", wg_cfg.sea_level), window, cx)
        });
        self.manifest_wg_lapse_rate_input.update(cx, |s, cx| {
            s.set_value(format!("{:.3}", wg_cfg.lapse_rate), window, cx)
        });
        self.manifest_wg_height_scale_input.update(cx, |s, cx| {
            s.set_value(format!("{:.1}", wg_cfg.height_scale), window, cx)
        });
        self.manifest_wg_cliff_slope_input.update(cx, |s, cx| {
            s.set_value(format!("{:.2}", wg_cfg.cliff_slope_threshold), window, cx)
        });

        self.sync_block_controls(window, cx);

        if let Some(bio) = self.project.biomes.get(self.selected_biome_index).cloned() {
            self.biome_name_input
                .update(cx, |s, cx| s.set_value(bio.name, window, cx));
            self.biome_temp_input.update(cx, |s, cx| {
                s.set_value(format!("{:.2}", bio.temperature), window, cx)
            });
            self.biome_hum_input.update(cx, |s, cx| {
                s.set_value(format!("{:.2}", bio.humidity), window, cx)
            });
            self.biome_base_height_input.update(cx, |s, cx| {
                s.set_value(format!("{:.1}", bio.base_height), window, cx)
            });
            self.biome_sub_depth_input.update(cx, |s, cx| {
                s.set_value(bio.subsurface_depth.to_string(), window, cx)
            });
            self.biome_ideal_height_input.update(cx, |s, cx| {
                s.set_value(format!("{:.2}", bio.ideal_height), window, cx)
            });
            for (input, depth) in self.biome_cave_depth_inputs.iter().zip(bio.cave_depth) {
                input.update(cx, |s, cx| s.set_value(depth.to_string(), window, cx));
            }
            self.biome_height_weight_input.update(cx, |s, cx| {
                s.set_value(format!("{:.2}", bio.height_weight), window, cx)
            });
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

        let structure_fields = match self.selected_structure {
            SelectedStructureKind::Static(idx) => self
                .project
                .static_structures
                .get(idx)
                .map(|structure| (structure.name.clone(), structure.size, structure.anchor_offset)),
            SelectedStructureKind::Procedural(idx) => {
                self.project.procedural_structures.get(idx).map(|structure| {
                    (
                        structure.name.clone(),
                        structure.max_extents,
                        structure.anchor_offset,
                    )
                })
            }
            SelectedStructureKind::Wfc(idx) => self
                .project
                .wfc_structures
                .get(idx)
                .map(|area| (area.name.clone(), area.rules.extents(), area.anchor_offset)),
        };
        if let Some((name, size, anchor_offset)) = structure_fields {
            self.structure_name_input
                .update(cx, |s, cx| s.set_value(name, window, cx));
            for (input, extent) in [
                &self.struct_size_x_input,
                &self.struct_size_y_input,
                &self.struct_size_z_input,
            ]
            .into_iter()
            .zip(size)
            {
                input.update(cx, |s, cx| s.set_value(extent.to_string(), window, cx));
            }
            for (input, offset) in [
                &self.struct_anchor_x_input,
                &self.struct_anchor_y_input,
                &self.struct_anchor_z_input,
            ]
            .into_iter()
            .zip(anchor_offset)
            {
                input.update(cx, |s, cx| s.set_value(offset.to_string(), window, cx));
            }
            let (fit, roads) = match self.selected_structure {
                SelectedStructureKind::Static(idx) => self
                    .project
                    .static_structures
                    .get(idx)
                    .map(|s| (s.terrain_fit.clone(), s.roads.clone())),
                SelectedStructureKind::Procedural(idx) => self
                    .project
                    .procedural_structures
                    .get(idx)
                    .map(|p| (p.terrain_fit.clone(), p.roads.clone())),
                SelectedStructureKind::Wfc(idx) => self
                    .project
                    .wfc_structures
                    .get(idx)
                    .map(|w| (w.terrain_fit.clone(), w.roads.clone())),
            }
            .unwrap_or((None, None));
            let fit = fit.unwrap_or_default();
            let roads = roads.unwrap_or_default();
            let fit_values = [
                fit.max_fill.to_string(),
                fit.max_cut.to_string(),
                fit.margin.to_string(),
                roads.width.to_string(),
                roads.max_slope.to_string(),
            ];
            for (input, text) in self.struct_fit_inputs.iter().zip(fit_values) {
                input.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
        self.sync_wfc_inputs(window, cx);
    }

    fn sync_block_choice_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let block_names: Vec<&str> = self
            .project
            .blocks
            .iter()
            .map(|block| block.name.as_str())
            .collect();
        let depleted_block = self
            .project
            .blocks
            .get(self.selected_block_index)
            .and_then(|block| block.fuel.as_ref())
            .map(|fuel| fuel.depleted_block.as_str())
            .unwrap_or_default();
        sync_searchable_select(
            &self.fuel_depleted_select,
            Some(options_with_current(&block_names, depleted_block)),
            Some(depleted_block),
            window,
            cx,
        );
        let texture_names: Vec<&str> = self
            .project
            .textures
            .values()
            .map(|texture| texture.logical_name.as_str())
            .collect();
        let tint_mask = self
            .project
            .blocks
            .get(self.selected_block_index)
            .and_then(|block| block.biome_tint.as_ref())
            .and_then(|tint| tint.mask.as_deref())
            .unwrap_or_default();
        let mut mask_options = vec![SearchableOption::new("", "(nenhuma)")];
        mask_options.extend(options_with_current(&texture_names, tint_mask));
        sync_searchable_select(
            &self.block_tint_mask_select,
            Some(mask_options),
            Some(tint_mask),
            window,
            cx,
        );
        let Some(biome) = self.project.biomes.get(self.selected_biome_index) else {
            return;
        };
        for (select, current) in [
            (&self.biome_surface_select, &biome.surface_block),
            (&self.biome_subsurface_select, &biome.subsurface_block),
            (&self.biome_deep_select, &biome.deep_block),
        ] {
            sync_searchable_select(
                select,
                Some(options_with_current(&block_names, current)),
                Some(current),
                window,
                cx,
            );
        }
        let plant = biome.plant_block.as_deref().unwrap_or_default();
        let mut plant_options = vec![SearchableOption::new("", "(nenhuma)")];
        plant_options.extend(options_with_current(&block_names, plant));
        sync_searchable_select(
            &self.biome_plant_select,
            Some(plant_options),
            Some(plant),
            window,
            cx,
        );
        let generators = self.project.detected_biome_generators();
        let generator_names: Vec<&str> = generators.iter().map(String::as_str).collect();
        let generator = biome.generator.as_deref().unwrap_or_default();
        let mut generator_options = vec![SearchableOption::new("", "(Padrão)")];
        generator_options.extend(options_with_current(&generator_names, generator));
        sync_searchable_select(
            &self.biome_generator_select,
            Some(generator_options),
            Some(generator),
            window,
            cx,
        );
    }

    fn sync_biome_atmosphere_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(atmosphere) = self
            .project
            .biomes
            .get(self.selected_biome_index)
            .and_then(|biome| biome.atmosphere.clone())
        else {
            return;
        };
        let fields = ATMOSPHERE_COLOR_FIELDS
            .into_iter()
            .map(|field| (AtmosphereInputField::Color(field), format_color(atmosphere.color(field))))
            .chain(ATMOSPHERE_NUMBER_FIELDS.into_iter().map(|field| {
                (
                    AtmosphereInputField::Number(field),
                    atmosphere.number(field).to_string(),
                )
            }));
        for (field, text) in fields {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |state, cx| state.set_value(text, window, cx));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &input,
                move |this, state, event: &InputEvent, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let text = state.read(cx).value().to_string();
                    let Some(atmosphere) = this
                        .project
                        .biomes
                        .get_mut(this.selected_biome_index)
                        .and_then(|biome| biome.atmosphere.as_mut())
                    else {
                        return;
                    };
                    let previous = atmosphere.clone();
                    match field {
                        AtmosphereInputField::Color(color_field) => {
                            if let Some(color) = parse_color(&text) {
                                atmosphere.set_color(color_field, color);
                            }
                        }
                        AtmosphereInputField::Number(number_field) => {
                            if let Ok(number) = text.trim().parse::<f32>()
                                && number.is_finite()
                            {
                                atmosphere.set_number(number_field, number);
                            }
                        }
                    }
                    if *atmosphere != previous {
                        this.mark_project_dirty();
                        cx.notify();
                    }
                },
            ));
            self.biome_atmosphere_inputs.push((field, input));
        }
    }

    pub fn sync_biome_dynamic_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_block_choice_selects(window, cx);
        self.biome_layer_inputs.clear();
        self.biome_spawn_inputs.clear();
        self.biome_custom_param_inputs.clear();
        self.biome_atmosphere_inputs.clear();
        self.biome_dynamic_subscriptions.clear();

        let Some(biome) = self.project.biomes.get(self.selected_biome_index).cloned() else {
            return;
        };

        for (pidx, &param_val) in biome.custom_params.iter().enumerate() {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |s, cx| {
                s.set_value(format!("{:.3}", param_val), window, cx)
            });
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &input,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                        && let Some(slot) = this
                            .project
                            .biomes
                            .get_mut(this.selected_biome_index)
                            .and_then(|b| b.custom_params.get_mut(pidx))
                    {
                        *slot = v;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                },
            ));
            self.biome_custom_param_inputs.push(input);
        }
        self.sync_biome_atmosphere_inputs(window, cx);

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
            octaves.update(cx, |s, cx| {
                s.set_value(layer.octaves.to_string(), window, cx)
            });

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
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                        && let Some(l) = this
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
                },
            ));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &frequency,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<f32>()
                        && let Some(l) = this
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
                },
            ));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &octaves,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<u32>()
                        && let Some(l) = this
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
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<u32>()
                        && let Some(sp) = this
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
                },
            ));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &min_y,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                        && let Some(sp) = this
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
                },
            ));
            self.biome_dynamic_subscriptions.push(cx.subscribe(
                &max_y,
                move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Ok(v) = state.read(cx).value().trim().parse::<i32>()
                        && let Some(sp) = this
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
        self.saved_folders = project.folders.clone();
        self.item_rename_origin = None;
        self.unsaved_memory_items = false;
        self.saved_static_structures = project.static_structures.clone();
        self.saved_procedural_structures = project.procedural_structures.clone();
        self.saved_wfc_structures = project.wfc_structures.clone();
        self.saved_scripts = project.scripts.clone();
        self.saved_ecs_components = project.ecs_components.clone();
        self.saved_ecs_systems = project.ecs_systems.clone();
        self.saved_ecs_scripts = project.ecs_scripts.clone();
        self.saved_mob_definitions = project.mob_definitions.clone();
        self.vegetation_editor.reset(&project);
        self.ore_editor.reset(&project);
        self.audio_editor.reset(&project);
        self.saved_mob_rigs = project.mob_rigs.clone();
        self.saved_blockbench_models = project.blockbench_models.clone();
        self.saved_manifest = project.manifest.clone();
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
        self.selected_structure = SelectedStructureKind::Static(0);
        self.sim_canvas = None;
        self.sim_canvas = None;
        self.selected_script_index = 0;
        self.selected_worldgen_script_index = 0;
        self.script_compiling = false;
        self.worldgen_validating = false;
        self.block_camera = OrbitCamera::for_block();
        self.structure_camera = OrbitCamera::for_structure(struct_size);
        self.biome_chunk_framed_scene = None;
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
        self.split_ecs_sources_on_load();
        self.refresh_mesh_select_items(window, cx);
        self.refresh_mob_rig_select_items(window, cx);
        self.sync_vegetation_controls(window, cx);
        self.sync_inputs(window, cx);
        self.sync_biome_dynamic_inputs(window, cx);
        self.sync_script_editor(window, cx);
        self.sync_ecs_component_inputs(window, cx);
        self.sync_ecs_system_inputs(window, cx);
        self.sync_ecs_unified_editor(window, cx);
        self.sync_active_tab_attachments(window, cx);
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

        for (name, tex) in self
            .project
            .textures
            .iter()
            .chain(&self.project.dependency_assets.textures)
        {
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
                        r.render_block_preview(block, &self.project, &icon_cam, 0.0, 48, 48)
                            .ok()
                    })
                    .and_then(|bgra| bgra_to_render_image(48, 48, bgra))
            } else if block.texture.primary().animation.is_some() {
                texture_frame_at(&self.project, block.texture.primary(), 0.0)
                    .and_then(|frame| rgba_to_render_image(frame.width, frame.height, &frame.rgba_pixels))
            } else {
                self.texture_thumbnails
                    .get(&block.texture.primary().name)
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
                    None,
                    &[],
                    96,
                    96,
                )
                .ok()
            }) && let Some(img) = bgra_to_render_image(96, 96, bgra)
            {
                self.structure_thumbnails
                    .insert(structure.name.clone(), img);
            }
        }

        self.thumbnails_dirty = false;
    }

    pub fn refresh_viewports(&mut self, window: &mut Window) {
        if self.thumbnails_dirty {
            self.rebuild_asset_thumbnails(window);
        }

        if self.active_tab == StudioTab::Mobs && self.mob_preview_dirty {
            let mob_keys = sorted_mob_keys(&self.project);
            let sel_key = mob_keys
                .get(self.selected_mob_index.min(mob_keys.len().saturating_sub(1)))
                .cloned();
            let (doc, half_extents) = sel_key
                .as_deref()
                .map(|key| {
                    let (doc, half_extents, _) = parse_mob_rig_for_key(&self.project, key);
                    (doc, half_extents)
                })
                .unwrap_or((None, [0.45, 0.55, 0.45]));
            if let Some(renderer) = self.gl_renderer.as_mut() {
                let rendered = if let (Some(rig), Some(anim_idx)) =
                    (doc.as_ref(), self.selected_mob_anim_index)
                    && let Some(clip) = rig.animations.get(anim_idx)
                {
                    let (poses, slot_frames) =
                        vox_vpack::bbmodel::evaluate_clip_pose(rig, Some(clip), self.mob_anim_time);
                    renderer.render_mob_rig_preview(
                        Some(rig),
                        Some((&poses, &slot_frames)),
                        half_extents,
                        self.mob_view_mode,
                        &self.mob_camera,
                        480,
                        360,
                    )
                } else {
                    renderer.render_mob_rig_preview(
                        doc.as_ref(),
                        None,
                        half_extents,
                        self.mob_view_mode,
                        &self.mob_camera,
                        480,
                        360,
                    )
                };
                if let Ok(pixels) = rendered {
                    self.mob_viewport_cache
                        .update_bgra(window, 480, 360, pixels);
                }
            }
            self.mob_preview_dirty = false;
        }

        if self.active_tab == StudioTab::Blocks && self.block_preview_dirty {
            if let (Some(renderer), Some(block)) = (
                self.gl_renderer.as_mut(),
                self.project.blocks.get(self.selected_block_index),
            ) && let Ok(pixels) =
                renderer.render_block_preview(
                    block,
                    &self.project,
                    &self.block_camera,
                    self.texture_animation_editor.preview_seconds(),
                    480,
                    360,
                )
            {
                self.block_viewport_cache
                    .update_bgra(window, 480, 360, pixels);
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
                self.noise_2d_cache.update_bgra(
                    window,
                    output.width,
                    output.height,
                    output.bgra_2d,
                );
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
                let scene = (self.selected_biome_index, self.noise_params.mode);
                if self.biome_chunk_framed_scene != Some(scene) {
                    self.biome_chunk_framed_scene = Some(scene);
                    self.reset_biome_chunk_camera();
                }
                self.biome_chunk_mesh_dirty = false;
                self.biome_chunk_render_dirty = true;
            }
            if self.biome_chunk_render_dirty {
                let [width, height] = self.biome_chunk_render_size(window.scale_factor());
                let show_anchor = matches!(
                    self.drag_mode,
                    DragMode::OrbitBiomeChunk | DragMode::PanBiomeChunk
                );
                if let Some(renderer) = self.gl_renderer.as_mut()
                    && let Ok(pixels) = renderer.render_biome_chunk_128_preview(
                        &self.biome_chunk_camera,
                        show_anchor,
                        width,
                        height,
                    )
                {
                    self.biome_chunk_cache
                        .update_bgra(window, width, height, pixels);
                }
                self.biome_chunk_render_dirty = false;
            }
        }

        if self.active_tab == StudioTab::Structures && self.structure_preview_dirty {
            let canvas_opt = self.active_structure_canvas().cloned();
            let trigger_boxes = self.trigger_box_outlines();
            if let (Some(renderer), Some(structure)) =
                (self.gl_renderer.as_mut(), canvas_opt.as_ref())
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
                let sloped_canvas = self
                    .structure_preview_slope
                    .then(|| Self::build_sloped_preview_canvas(&self.project, structure));
                let render_target = sloped_canvas.as_ref().unwrap_or(structure);
                let mesh_revision = if self.structure_preview_slope {
                    None
                } else {
                    match self.selected_structure {
                        SelectedStructureKind::Wfc(_) => Some(self.wfc_editor.mesh_revision),
                        _ => None,
                    }
                };
                if let Ok(pixels) = renderer.render_structure_preview(
                    render_target,
                    &self.project,
                    &self.structure_camera,
                    self.active_slice_y,
                    hover_voxel,
                    hover_place,
                    box_preview,
                    mesh_revision,
                    &trigger_boxes,
                    640,
                    500,
                ) {
                    self.structure_viewport_cache
                        .update_bgra(window, 640, 500, pixels);
                }
            }
            self.structure_preview_dirty = false;
        }

        if self.active_tab == StudioTab::WorldgenGraphs {
            if self.graph_preview_dirty {
                self.refresh_graph_preview(window);
            }
            if self.graph_chunk_mesh_dirty {
                if let Some(renderer) = self.gl_renderer.as_mut() {
                    renderer.rebuild_graph_chunk_128(
                        &self.project,
                        self.selected_graph_index,
                        &self.noise_params,
                        self.graph_preview_world_mode,
                    );
                }
                self.graph_chunk_mesh_dirty = false;
                self.graph_chunk_render_dirty = true;
            }
            if self.graph_chunk_render_dirty {
                let (render_w, render_h) = if self.graph_center_view == GraphCenterView::Voxel3D {
                    (768, 540)
                } else {
                    (340, 240)
                };
                if let Some(renderer) = self.gl_renderer.as_mut()
                    && let Ok(pixels) =
                        renderer.render_graph_chunk_128(render_w, render_h, &self.graph_chunk_camera)
                {
                    self.graph_chunk_cache
                        .update_bgra(window, render_w, render_h, pixels);
                }
                self.graph_chunk_render_dirty = false;
            }
        }
    }

    pub fn set_graph_center_view(&mut self, view: GraphCenterView, cx: &mut Context<Self>) {
        if self.graph_center_view != view {
            self.graph_center_view = view;
            self.graph_preview_dirty = true;
            self.graph_chunk_render_dirty = true;
            self.graph_quick_add_menu = None;
            self.graph_selection_box = None;
            cx.notify();
        }
    }

    pub fn open_graph_quick_add_menu(
        &mut self,
        canvas_pos: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inv_zoom = 1.0 / self.graph_canvas_zoom.max(0.01);
        let world_pos = [
            (canvas_pos[0] - self.graph_canvas_pan[0]) * inv_zoom,
            (canvas_pos[1] - self.graph_canvas_pan[1]) * inv_zoom,
        ];
        self.graph_quick_add_menu = Some(GraphQuickAddMenu {
            canvas_pos,
            world_pos,
            pending_pin: self.graph_pending_pin,
        });
        self.graph_quick_add_filter_input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub fn close_graph_quick_add_menu(&mut self, cx: &mut Context<Self>) {
        if self.graph_quick_add_menu.take().is_some() {
            cx.notify();
        }
    }

    pub fn spawn_graph_node_from_quick_menu(
        &mut self,
        kind: vox_vpack::NoiseNodeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.graph_quick_add_menu.take() else {
            return;
        };
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            self.graph_pending_pin = None;
            cx.notify();
            return;
        };
        let next_id = graph
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .max()
            .unwrap_or(0)
            + 1;
        graph
            .document
            .nodes
            .push(default_node_for_kind(next_id, kind, menu.world_pos));
        graph.dirty = true;
        self.selected_graph_node_id = Some(next_id);
        self.selected_graph_node_ids.clear();
        self.selected_graph_node_ids.insert(next_id);
        self.graph_pending_pin = None;
        self.graph_preview_dirty = true;
        self.mark_project_dirty();

        if let Some(pending) = menu.pending_pin {
            match pending {
                PendingGraphPin::Output { node_id } => {
                    if !input_pins_for_kind(kind).is_empty() {
                        self.connect_graph_nodes(node_id, next_id, 0);
                    }
                }
                PendingGraphPin::Input { node_id, slot } => {
                    if node_has_output(kind) {
                        self.connect_graph_nodes(next_id, node_id, slot);
                    }
                }
            }
        }

        self.sync_graph_node_inputs(window, cx);
        cx.notify();
    }

    pub fn select_worldgen_graph(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < self.project.worldgen_graphs.len() {
            self.selected_graph_index = index;
            let first_id = self.project.worldgen_graphs[index]
                .document
                .nodes
                .first()
                .map(|n| n.id);
            self.selected_graph_node_id = first_id;
            self.selected_graph_node_ids.clear();
            if let Some(id) = first_id {
                self.selected_graph_node_ids.insert(id);
            }
            self.graph_pending_pin = None;
            self.graph_quick_add_menu = None;
            self.graph_selection_box = None;
            self.graph_preview_dirty = true;
            self.graph_chunk_mesh_dirty = true;
            self.graph_chunk_render_dirty = true;
            self.sync_graph_node_inputs(window, cx);
            cx.notify();
        }
    }

    pub fn add_new_worldgen_graph(
        &mut self,
        template: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut suffix = self.project.worldgen_graphs.len() + 1;
        let name = loop {
            let candidate = format!("{}_{}", template, suffix);
            if !self
                .project
                .worldgen_graphs
                .iter()
                .any(|g| g.name == candidate)
            {
                break candidate;
            }
            suffix += 1;
        };
        let document = create_template_graph_document(&self.project.manifest.id, &name, template);
        let first_node_id = document.nodes.first().map(|n| n.id);
        self.project.worldgen_graphs.push(WorldgenGraphAsset {
            name: name.clone(),
            document,
            dirty: true,
        });
        self.selected_graph_index = self.project.worldgen_graphs.len().saturating_sub(1);
        self.selected_graph_node_id = first_node_id;
        self.selected_graph_node_ids.clear();
        if let Some(id) = first_node_id {
            self.selected_graph_node_ids.insert(id);
        }
        self.graph_pending_pin = None;
        self.graph_quick_add_menu = None;
        self.graph_selection_box = None;
        self.graph_preview_dirty = true;
        self.mark_project_dirty();
        self.sync_graph_node_inputs(window, cx);
        self.status_message = format!("Grafo '{}' criado ({})", name, template);
        cx.notify();
    }

    pub fn save_selected_worldgen_graph(&mut self) {
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            return;
        };
        let name = graph.name.clone();
        if let Some(root) = self.project.source_path.clone().filter(|p| p.is_dir()) {
            let dir = root.join("worldgen/graphs");
            if let Ok(()) = std::fs::create_dir_all(&dir)
                && let Ok(bytes) = serde_json::to_vec_pretty(&graph.document)
                && std::fs::write(dir.join(format!("{}.vgraph.json", name)), bytes).is_ok()
            {
                graph.dirty = false;
                self.status_message = format!("Grafo '{}.vgraph.json' salvo", name);
                return;
            }
        }
        graph.dirty = false;
        self.unsaved_memory_items = true;
        self.status_message = format!("Grafo '{}' marcado como salvo no projeto", name);
    }

    pub fn delete_selected_worldgen_graph(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_graph_index >= self.project.worldgen_graphs.len() {
            return;
        }
        let removed = self.project.worldgen_graphs.remove(self.selected_graph_index);
        if self.selected_graph_index >= self.project.worldgen_graphs.len()
            && self.selected_graph_index > 0
        {
            self.selected_graph_index -= 1;
        }
        let first_id = self
            .project
            .worldgen_graphs
            .get(self.selected_graph_index)
            .and_then(|g| g.document.nodes.first().map(|n| n.id));
        self.selected_graph_node_id = first_id;
        self.selected_graph_node_ids.clear();
        if let Some(id) = first_id {
            self.selected_graph_node_ids.insert(id);
        }
        self.graph_pending_pin = None;
        self.graph_quick_add_menu = None;
        self.graph_selection_box = None;
        self.graph_preview_dirty = true;
        self.mark_project_dirty();
        self.sync_graph_node_inputs(window, cx);
        self.status_message = format!("Grafo '{}' excluido", removed.name);
        cx.notify();
    }

    pub fn select_graph_node(
        &mut self,
        node_id: u32,
        additive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if additive {
            if self.selected_graph_node_ids.contains(&node_id) {
                self.selected_graph_node_ids.remove(&node_id);
                if self.selected_graph_node_id == Some(node_id) {
                    self.selected_graph_node_id =
                        self.selected_graph_node_ids.iter().next_back().copied();
                }
            } else {
                self.selected_graph_node_ids.insert(node_id);
                self.selected_graph_node_id = Some(node_id);
            }
        } else if !self.selected_graph_node_ids.contains(&node_id) {
            self.selected_graph_node_ids.clear();
            self.selected_graph_node_ids.insert(node_id);
            self.selected_graph_node_id = Some(node_id);
        } else {
            self.selected_graph_node_id = Some(node_id);
        }
        self.sync_graph_node_inputs(window, cx);
    }

    pub fn select_graph_nodes_in_box(
        &mut self,
        box_min: [f32; 2],
        box_max: [f32; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(graph) = self.project.worldgen_graphs.get(self.selected_graph_index) else {
            return;
        };
        let selected = nodes_in_selection_box(&graph.document, box_min, box_max);
        self.selected_graph_node_ids = selected;
        self.selected_graph_node_id = self.selected_graph_node_ids.iter().next_back().copied();
        self.sync_graph_node_inputs(window, cx);
        cx.notify();
    }

    pub fn move_selected_graph_nodes(&mut self, delta_x: f32, delta_y: f32) {
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            return;
        };
        let mut moved = false;
        if self.selected_graph_node_ids.is_empty() {
            if let Some(node_id) = self.selected_graph_node_id
                && let Some(node) = graph.document.nodes.iter_mut().find(|n| n.id == node_id)
            {
                node.position[0] += delta_x;
                node.position[1] += delta_y;
                moved = true;
            }
        } else {
            for node in &mut graph.document.nodes {
                if self.selected_graph_node_ids.contains(&node.id) {
                    node.position[0] += delta_x;
                    node.position[1] += delta_y;
                    moved = true;
                }
            }
        }
        if moved {
            graph.dirty = true;
            self.mark_project_dirty();
        }
    }

    pub fn copy_selected_graph_nodes(&mut self) {
        let Some(graph) = self.project.worldgen_graphs.get(self.selected_graph_index) else {
            return;
        };
        if let Some(clipboard) =
            copy_nodes_to_clipboard(&graph.document, &self.selected_graph_node_ids)
        {
            let count = clipboard.nodes.len();
            self.graph_clipboard = Some(clipboard);
            self.status_message = format!("{} no(s) copiado(s)", count);
        }
    }

    pub fn paste_graph_nodes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clipboard) = self.graph_clipboard.clone() else {
            return;
        };
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            return;
        };
        let new_ids = paste_clipboard_into_document(&mut graph.document, &clipboard, [40.0, 40.0]);
        if new_ids.is_empty() {
            return;
        }
        graph.dirty = true;
        self.selected_graph_node_ids.clear();
        for id in &new_ids {
            self.selected_graph_node_ids.insert(*id);
        }
        self.selected_graph_node_id = new_ids.last().copied();
        self.graph_preview_dirty = true;
        self.mark_project_dirty();
        self.sync_graph_node_inputs(window, cx);
        self.status_message = format!("{} no(s) colado(s)", new_ids.len());
        cx.notify();
    }

    pub fn duplicate_selected_graph_nodes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_selected_graph_nodes();
        self.paste_graph_nodes(window, cx);
    }

    pub fn delete_selected_graph_nodes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_graph_node_ids.is_empty() {
            if let Some(node_id) = self.selected_graph_node_id {
                self.delete_node_from_selected_graph(node_id, window, cx);
            }
            return;
        }
        let ids_to_delete = self.selected_graph_node_ids.clone();
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            return;
        };
        delete_nodes_from_document(&mut graph.document, &ids_to_delete);
        graph.dirty = true;
        self.selected_graph_node_ids.clear();
        self.selected_graph_node_id = graph.document.nodes.first().map(|n| n.id);
        if let Some(first_id) = self.selected_graph_node_id {
            self.selected_graph_node_ids.insert(first_id);
        }
        if let Some(pending) = self.graph_pending_pin {
            let pending_node_id = match pending {
                PendingGraphPin::Output { node_id } => node_id,
                PendingGraphPin::Input { node_id, .. } => node_id,
            };
            if ids_to_delete.contains(&pending_node_id) {
                self.graph_pending_pin = None;
            }
        }
        self.graph_preview_dirty = true;
        self.mark_project_dirty();
        self.sync_graph_node_inputs(window, cx);
        self.status_message = format!("{} no(s) excluido(s)", ids_to_delete.len());
        cx.notify();
    }

    pub fn add_node_to_selected_graph(
        &mut self,
        kind: vox_vpack::NoiseNodeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            return;
        };
        let next_id = graph
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .max()
            .unwrap_or(0)
            + 1;
        let offset = (graph.document.nodes.len() as f32) * 24.0;
        let pos = [
            120.0 + (offset % 240.0) - self.graph_canvas_pan[0],
            120.0 + (offset % 180.0) - self.graph_canvas_pan[1],
        ];
        graph
            .document
            .nodes
            .push(default_node_for_kind(next_id, kind, pos));
        graph.dirty = true;
        self.selected_graph_node_id = Some(next_id);
        self.selected_graph_node_ids.clear();
        self.selected_graph_node_ids.insert(next_id);
        self.graph_preview_dirty = true;
        self.mark_project_dirty();
        self.sync_graph_node_inputs(window, cx);
        cx.notify();
    }

    pub fn delete_node_from_selected_graph(
        &mut self,
        node_id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            return;
        };
        let mut to_remove = BTreeSet::new();
        to_remove.insert(node_id);
        delete_nodes_from_document(&mut graph.document, &to_remove);
        graph.dirty = true;
        self.selected_graph_node_ids.remove(&node_id);
        if self.selected_graph_node_id == Some(node_id) {
            self.selected_graph_node_id = self
                .selected_graph_node_ids
                .iter()
                .next_back()
                .copied()
                .or_else(|| graph.document.nodes.first().map(|n| n.id));
            if let Some(id) = self.selected_graph_node_id {
                self.selected_graph_node_ids.insert(id);
            }
        }
        if let Some(pending) = self.graph_pending_pin {
            let pending_node_id = match pending {
                PendingGraphPin::Output { node_id } => node_id,
                PendingGraphPin::Input { node_id, .. } => node_id,
            };
            if pending_node_id == node_id {
                self.graph_pending_pin = None;
            }
        }
        self.graph_preview_dirty = true;
        self.mark_project_dirty();
        self.sync_graph_node_inputs(window, cx);
        cx.notify();
    }

    pub fn connect_graph_nodes(&mut self, from_node: u32, to_node: u32, to_slot: u32) {
        if from_node == to_node {
            return;
        }
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            return;
        };
        graph
            .document
            .connections
            .retain(|c| !(c.to_node == to_node && c.to_slot == to_slot));
        graph
            .document
            .connections
            .push(vox_vpack::NoiseConnection {
                from_node,
                to_node,
                to_slot,
            });
        graph.dirty = true;
        self.graph_preview_dirty = true;
        self.mark_project_dirty();
    }

    pub fn disconnect_graph_slot(&mut self, to_node: u32, to_slot: u32) {
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            return;
        };
        graph
            .document
            .connections
            .retain(|c| !(c.to_node == to_node && c.to_slot == to_slot));
        graph.dirty = true;
        self.graph_preview_dirty = true;
        self.mark_project_dirty();
    }

    pub fn update_selected_graph_node<F>(&mut self, f: F)
    where
        F: FnOnce(&mut vox_vpack::NoiseGraphNode),
    {
        let Some(node_id) = self.selected_graph_node_id else {
            return;
        };
        let Some(graph) = self
            .project
            .worldgen_graphs
            .get_mut(self.selected_graph_index)
        else {
            return;
        };
        if let Some(node) = graph.document.nodes.iter_mut().find(|n| n.id == node_id) {
            f(node);
            graph.dirty = true;
            self.graph_preview_dirty = true;
            self.graph_chunk_mesh_dirty = true;
            self.graph_chunk_render_dirty = true;
            self.mark_project_dirty();
        }
    }

    pub fn set_graph_canvas_zoom(&mut self, new_zoom: f32, anchor_local: Option<[f32; 2]>) {
        let clamped_zoom = new_zoom.clamp(0.35, 2.2);
        let old_zoom = self.graph_canvas_zoom.max(0.01);
        if let Some([ax, ay]) = anchor_local {
            let world_x = (ax - self.graph_canvas_pan[0]) / old_zoom;
            let world_y = (ay - self.graph_canvas_pan[1]) / old_zoom;
            self.graph_canvas_pan[0] = ax - world_x * clamped_zoom;
            self.graph_canvas_pan[1] = ay - world_y * clamped_zoom;
        }
        self.graph_canvas_zoom = clamped_zoom;
    }

    pub fn frame_graph_canvas(&mut self) {
        let Some(graph) = self.project.worldgen_graphs.get(self.selected_graph_index) else {
            self.graph_canvas_pan = [0.0, 0.0];
            self.graph_canvas_zoom = 1.0;
            return;
        };
        if graph.document.nodes.is_empty() {
            self.graph_canvas_pan = [0.0, 0.0];
            self.graph_canvas_zoom = 1.0;
            return;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for node in &graph.document.nodes {
            min_x = min_x.min(node.position[0]);
            min_y = min_y.min(node.position[1]);
            max_x = max_x.max(node.position[0] + 200.0);
            max_y = max_y.max(node.position[1] + 150.0);
        }
        let canvas_w = f32::from(self.graph_canvas_bounds.size.width).max(600.0);
        let canvas_h = f32::from(self.graph_canvas_bounds.size.height).max(400.0);
        let span_x = (max_x - min_x).max(200.0);
        let span_y = (max_y - min_y).max(160.0);
        let zoom = ((canvas_w - 80.0) / span_x)
            .min((canvas_h - 80.0) / span_y)
            .clamp(0.45, 1.35);
        let center_x = (min_x + max_x) * 0.5;
        let center_y = (min_y + max_y) * 0.5;
        self.graph_canvas_zoom = zoom;
        self.graph_canvas_pan = [
            canvas_w * 0.5 - center_x * zoom,
            canvas_h * 0.5 - center_y * zoom,
        ];
    }

    pub fn rebuild_graph_slider_range(
        &mut self,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (min_text, max_text, step_text, cur_min, cur_max, cur_step) = {
            let field = match slot {
                0 => &self.graph_node_octaves_slider,
                1 => &self.graph_node_seed_offset_slider,
                2 => &self.graph_node_param0_slider,
                3 => &self.graph_node_param1_slider,
                4 => &self.graph_node_param2_slider,
                _ => &self.graph_node_param3_slider,
            };
            (
                field.min_input.read(cx).value().to_string(),
                field.max_input.read(cx).value().to_string(),
                field.step_input.read(cx).value().to_string(),
                field.min,
                field.max,
                field.step,
            )
        };
        let new_min = min_text.trim().parse::<f32>().unwrap_or(cur_min);
        let new_max = max_text.trim().parse::<f32>().unwrap_or(cur_max);
        let new_step = step_text.trim().parse::<f32>().unwrap_or(cur_step);
        let new_slider = {
            let field = match slot {
                0 => &mut self.graph_node_octaves_slider,
                1 => &mut self.graph_node_seed_offset_slider,
                2 => &mut self.graph_node_param0_slider,
                3 => &mut self.graph_node_param1_slider,
                4 => &mut self.graph_node_param2_slider,
                _ => &mut self.graph_node_param3_slider,
            };
            let slider = field.rebuild_slider(new_min, new_max, new_step, cx);
            self.suppress_graph_inspector_sync = true;
            field.sync_range_inputs(window, cx);
            self.suppress_graph_inspector_sync = false;
            slider
        };
        if slot < self.graph_slider_subscriptions.len() {
            self.graph_slider_subscriptions[slot] =
                subscribe_graph_slider(&new_slider, slot, window, cx);
        }
        cx.notify();
    }

    pub fn sync_graph_node_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(node_id) = self.selected_graph_node_id else {
            return;
        };
        let Some(node) = self
            .project
            .worldgen_graphs
            .get(self.selected_graph_index)
            .and_then(|g| g.document.nodes.iter().find(|n| n.id == node_id))
            .cloned()
        else {
            return;
        };
        self.suppress_graph_inspector_sync = true;

        sync_searchable_select(
            &self.graph_node_noise_type_select,
            None,
            Some(&node.noise_type.to_string()),
            window,
            cx,
        );
        sync_searchable_select(
            &self.graph_node_sub_op_select,
            Some(sub_op_options_for_kind(node.kind)),
            Some(&node.sub_op.to_string()),
            window,
            cx,
        );
        let subgraph_options: Vec<SearchableOption> = self
            .project
            .worldgen_graphs
            .iter()
            .map(|g| SearchableOption::new(g.document.id.clone(), g.document.id.clone()))
            .collect();
        sync_searchable_select(
            &self.graph_node_subgraph_select,
            Some(subgraph_options),
            node.subgraph_id.as_deref(),
            window,
            cx,
        );

        self.graph_node_octaves_slider
            .sync_value(node.octaves as f32, window, cx);
        self.graph_node_seed_offset_slider
            .sync_value(node.seed_offset as f32, window, cx);
        self.graph_node_param0_slider
            .sync_value(node.param0, window, cx);
        self.graph_node_param1_slider
            .sync_value(node.param1, window, cx);
        self.graph_node_param2_slider
            .sync_value(node.param2, window, cx);
        self.graph_node_param3_slider
            .sync_value(node.param3, window, cx);

        self.suppress_graph_inspector_sync = false;
    }

    fn apply_preview_seed(&mut self, seed: u32) {
        if self.noise_params.seed != seed {
            self.noise_params.seed = seed;
            self.graph_preview_dirty = true;
            self.vegetation_editor.map.invalidate();
            self.mark_biome_visuals_dirty();
        }
    }

    fn biome_chunk_render_size(&self, scale_factor: f32) -> [u32; 2] {
        let size = self.biome_chunk_viewport_bounds.size;
        let width = f32::from(size.width) * scale_factor;
        let height = f32::from(size.height) * scale_factor;
        if width < 1.0 || height < 1.0 {
            return BIOME_CHUNK_FALLBACK_RENDER_SIZE;
        }
        let reduction = (BIOME_CHUNK_MAX_RENDER_SIDE / width.max(height)).min(1.0);
        [width, height].map(|side| (side * reduction).round().max(1.0) as u32)
    }

    fn refresh_graph_preview(&mut self, window: &mut Window) {
        self.graph_preview_dirty = false;
        self.graph_chunk_mesh_dirty = true;
        self.graph_chunk_render_dirty = true;
        let Some(graph) = self.project.worldgen_graphs.get(self.selected_graph_index) else {
            self.last_graph_preview_stats = None;
            return;
        };
        let mut params = self.noise_params.clone();
        if self.graph_center_view == GraphCenterView::Map2D {
            params.width = 512;
            params.height = 512;
            params.cross_section_height = 128;
        } else {
            params.width = 256;
            params.height = 256;
            params.cross_section_height = 84;
        }
        if let Ok(output) = generate_graph_preview(&self.project, &graph.document.id, &params) {
            self.last_graph_preview_stats =
                Some((output.min_height, output.max_height, output.mean_height));
            self.graph_preview_2d_cache.update_bgra(
                window,
                output.width,
                output.height,
                output.bgra_2d,
            );
            self.graph_preview_cross_cache.update_bgra(
                window,
                output.cross_section_width,
                output.cross_section_height,
                output.bgra_cross_section,
            );
        } else {
            self.last_graph_preview_stats = None;
        }
    }

    fn is_any_graph_slider_input_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        let fields = [
            &self.graph_node_octaves_slider,
            &self.graph_node_seed_offset_slider,
            &self.graph_node_param0_slider,
            &self.graph_node_param1_slider,
            &self.graph_node_param2_slider,
            &self.graph_node_param3_slider,
        ];
        fields.iter().any(|field| {
            field.input.read(cx).focus_handle(cx).is_focused(window)
                || field.min_input.read(cx).focus_handle(cx).is_focused(window)
                || field.max_input.read(cx).focus_handle(cx).is_focused(window)
                || field.step_input.read(cx).focus_handle(cx).is_focused(window)
        })
    }
}

impl VoxModStudioApp {
    pub(crate) fn is_tab_dirty(&self, tab: StudioTab) -> bool {
        let folders_changed = folder_collection_of_tab(tab).is_some_and(|collection| {
            self.project.folders.collection(collection) != self.saved_folders.collection(collection)
        });
        folders_changed || self.are_tab_items_dirty(tab)
    }

    fn are_tab_items_dirty(&self, tab: StudioTab) -> bool {
        match tab {
            StudioTab::Blocks => self.project.blocks != self.saved_blocks,
            StudioTab::Biomes => self.project.biomes != self.saved_biomes,
            StudioTab::Structures => {
                self.project.static_structures != self.saved_static_structures
                    || self.project.procedural_structures != self.saved_procedural_structures
                    || self.project.wfc_structures != self.saved_wfc_structures
            }
            StudioTab::Mobs => {
                self.project.mob_definitions != self.saved_mob_definitions
                    || self.project.mob_rigs != self.saved_mob_rigs
                    || self.project.blockbench_models != self.saved_blockbench_models
            }
            StudioTab::Vegetation => self.project.vegetation != self.vegetation_editor.saved,
            StudioTab::Ores => self.project.ores != self.ore_editor.saved,
            StudioTab::Audio => self.audio_editor.is_dirty(&self.project),
            StudioTab::Ecs => {
                self.project.ecs_components != self.saved_ecs_components
                    || self.project.ecs_systems != self.saved_ecs_systems
                    || self.project.ecs_scripts != self.saved_ecs_scripts
            }
            StudioTab::Scripts => {
                self.project.scripts != self.saved_scripts
                    || self.project.worldgen_scripts != self.saved_worldgen_scripts
            }
            StudioTab::WorldgenGraphs => self.project.worldgen_graphs.iter().any(|g| g.dirty),
            StudioTab::Manifest => self.project.manifest != self.saved_manifest,
        }
    }

    pub(crate) fn is_section_collapsed(&self, id: &str) -> bool {
        self.layout_prefs.collapsed_sections.contains(id)
    }

    pub(crate) fn toggle_section(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.layout_prefs.collapsed_sections.contains(id) {
            self.layout_prefs.collapsed_sections.remove(id);
        } else {
            self.layout_prefs.collapsed_sections.insert(id.to_string());
        }
        save_layout_prefs(&self.layout_prefs);
        cx.notify();
    }

    pub(crate) fn set_section_expanded(&mut self, id: &str) {
        if self.layout_prefs.collapsed_sections.remove(id) {
            save_layout_prefs(&self.layout_prefs);
        }
    }

    pub(crate) fn toggle_dock_collapsed(&mut self, cx: &mut Context<Self>) {
        self.layout_prefs.dock_collapsed = !self.layout_prefs.dock_collapsed;
        save_layout_prefs(&self.layout_prefs);
        cx.notify();
    }

    pub(crate) fn effective_inspector_collapsed(&self, window: &Window) -> bool {
        self.layout_prefs.inspector_collapsed
            || window.viewport_size().width < px(crate::ui::theme::MIN_WINDOW_WIDTH)
    }

    pub(crate) fn effective_dock_height(&self, window: &Window) -> f32 {
        let max_h = (f32::from(window.viewport_size().height)
            * crate::ui::theme::DOCK_MAX_HEIGHT_RATIO)
            .max(crate::ui::theme::DOCK_MIN_HEIGHT);
        self.layout_prefs
            .dock_height
            .clamp(crate::ui::theme::DOCK_MIN_HEIGHT, max_h)
    }

    pub(crate) fn start_nav_resize(&mut self, start_x: f32) {
        self.drag_mode = DragMode::ResizeNavPanel;
        self.resize_drag_start_pos = start_x;
        self.resize_drag_start_size = self.layout_prefs.nav_width;
    }

    pub(crate) fn start_inspector_resize(&mut self, start_x: f32) {
        self.drag_mode = DragMode::ResizeInspectorPanel;
        self.resize_drag_start_pos = start_x;
        self.resize_drag_start_size = self.layout_prefs.inspector_width;
    }

    pub(crate) fn start_dock_resize(&mut self, start_y: f32) {
        self.drag_mode = DragMode::ResizeBottomDock;
        self.resize_drag_start_pos = start_y;
        self.resize_drag_start_size = self.layout_prefs.dock_height;
    }

    pub(crate) fn set_biome_cave_depth(
        &mut self,
        side: usize,
        depth: u32,
        cx: &mut Context<Self>,
    ) {
        if let Some(biome) = self.project.biomes.get_mut(self.selected_biome_index)
            && biome.cave_depth[side] != depth
        {
            biome.cave_depth[side] = depth.min(MAX_CAVE_BIOME_DEPTH);
            self.mark_project_dirty();
            cx.notify();
        }
    }

    pub(crate) fn start_number_field_scrub(&mut self, target: NumberFieldTarget, start_x: f32) {
        let start_value = self.number_field_ref(target).value;
        self.drag_mode = DragMode::ScrubNumberField {
            target,
            start_x,
            start_value,
        };
    }

    pub(crate) fn open_number_field_config(
        &mut self,
        target: NumberFieldTarget,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            NumberFieldTarget::GraphOctaves => {
                self.graph_node_octaves_slider.sync_range_inputs(window, cx);
            }
            NumberFieldTarget::GraphSeedOffset => {
                self.graph_node_seed_offset_slider
                    .sync_range_inputs(window, cx);
            }
            NumberFieldTarget::GraphParam(0) => {
                self.graph_node_param0_slider.sync_range_inputs(window, cx);
            }
            NumberFieldTarget::GraphParam(1) => {
                self.graph_node_param1_slider.sync_range_inputs(window, cx);
            }
            NumberFieldTarget::GraphParam(2) => {
                self.graph_node_param2_slider.sync_range_inputs(window, cx);
            }
            NumberFieldTarget::GraphParam(_) => {
                self.graph_node_param3_slider.sync_range_inputs(window, cx);
            }
            NumberFieldTarget::Vegetation(number) => {
                self.vegetation_editor.number_mut(number).sync_range_inputs(window, cx);
            }
            NumberFieldTarget::MobSpawn(number) => {
                self.mob_spawn_editor.number_mut(number).sync_range_inputs(window, cx);
            }
            NumberFieldTarget::TextureAnimation(number) => {
                self.texture_animation_editor.number_mut(number).sync_range_inputs(window, cx);
            }
            NumberFieldTarget::Audio(number) => {
                self.audio_editor.number_mut(number).sync_range_inputs(window, cx);
            }
        }
        self.list_context_menu = None;
        self.active_popover = Some(ActivePopover::NumberFieldConfig { target, pos });
        cx.notify();
    }

    fn number_field_ref(&self, target: NumberFieldTarget) -> &NumericSliderField {
        match target {
            NumberFieldTarget::GraphOctaves => &self.graph_node_octaves_slider,
            NumberFieldTarget::GraphSeedOffset => &self.graph_node_seed_offset_slider,
            NumberFieldTarget::GraphParam(0) => &self.graph_node_param0_slider,
            NumberFieldTarget::GraphParam(1) => &self.graph_node_param1_slider,
            NumberFieldTarget::GraphParam(2) => &self.graph_node_param2_slider,
            NumberFieldTarget::GraphParam(_) => &self.graph_node_param3_slider,
            NumberFieldTarget::Vegetation(number) => self.vegetation_editor.number(number),
            NumberFieldTarget::MobSpawn(number) => self.mob_spawn_editor.number(number),
            NumberFieldTarget::TextureAnimation(number) => {
                self.texture_animation_editor.number(number)
            }
            NumberFieldTarget::Audio(number) => self.audio_editor.number(number),
        }
    }

    fn apply_number_field_value(
        &mut self,
        target: NumberFieldTarget,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let slot = match target {
            NumberFieldTarget::GraphOctaves => 0,
            NumberFieldTarget::GraphSeedOffset => 1,
            NumberFieldTarget::GraphParam(index) => 2 + index.min(3),
            NumberFieldTarget::Vegetation(number) => {
                self.apply_vegetation_number(number, value, window, cx);
                return;
            }
            NumberFieldTarget::MobSpawn(number) => {
                self.apply_mob_spawn_number(number, value, window, cx);
                return;
            }
            NumberFieldTarget::TextureAnimation(number) => {
                self.apply_texture_animation_number(number, value, window, cx);
                return;
            }
            NumberFieldTarget::Audio(number) => {
                self.apply_audio_number(number, value, window, cx);
                return;
            }
        };
        self.apply_graph_slider_value(slot, value, window, cx);
    }

    pub(crate) fn apply_graph_slider_value(
        &mut self,
        slot: usize,
        raw_val: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.suppress_graph_inspector_sync {
            return;
        }
        self.suppress_graph_inspector_sync = true;
        match slot {
            0 => {
                let clamped = raw_val.round().clamp(1.0, 8.0);
                self.graph_node_octaves_slider.sync_value(clamped, window, cx);
                self.update_selected_graph_node(|n| n.octaves = clamped as u32);
            }
            1 => {
                let clamped = raw_val.round().max(0.0);
                self.graph_node_seed_offset_slider
                    .sync_value(clamped, window, cx);
                self.update_selected_graph_node(|n| n.seed_offset = clamped as u32);
            }
            2 => {
                self.graph_node_param0_slider.sync_value(raw_val, window, cx);
                self.update_selected_graph_node(|n| n.param0 = raw_val);
            }
            3 => {
                self.graph_node_param1_slider.sync_value(raw_val, window, cx);
                self.update_selected_graph_node(|n| n.param1 = raw_val);
            }
            4 => {
                self.graph_node_param2_slider.sync_value(raw_val, window, cx);
                self.update_selected_graph_node(|n| n.param2 = raw_val);
            }
            _ => {
                self.graph_node_param3_slider.sync_value(raw_val, window, cx);
                self.update_selected_graph_node(|n| n.param3 = raw_val);
            }
        }
        self.suppress_graph_inspector_sync = false;
        cx.notify();
    }

    fn sync_all_saved_snapshots(&mut self) {
        self.project.dirty = false;
        self.unsaved_memory_items = false;
        self.saved_blocks = self.project.blocks.clone();
        self.saved_biomes = self.project.biomes.clone();
        self.saved_folders = self.project.folders.clone();
        self.saved_static_structures = self.project.static_structures.clone();
        self.saved_procedural_structures = self.project.procedural_structures.clone();
        self.saved_wfc_structures = self.project.wfc_structures.clone();
        self.saved_scripts = self.project.scripts.clone();
        self.saved_ecs_components = self.project.ecs_components.clone();
        self.saved_ecs_systems = self.project.ecs_systems.clone();
        self.saved_ecs_scripts = self.project.ecs_scripts.clone();
        self.saved_mob_definitions = self.project.mob_definitions.clone();
        self.vegetation_editor.mark_saved(&self.project);
        self.ore_editor.mark_saved(&self.project);
        self.audio_editor.mark_saved(&self.project);
        self.saved_mob_rigs = self.project.mob_rigs.clone();
        self.saved_blockbench_models = self.project.blockbench_models.clone();
        self.saved_worldgen_scripts = self.project.worldgen_scripts.clone();
        self.saved_manifest = self.project.manifest.clone();
        for graph in &mut self.project.worldgen_graphs {
            graph.dirty = false;
        }
    }

    pub fn reload_project_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.project.source_path.clone() else {
            self.status_message =
                "Mod ainda não está salvo em disco (abra uma pasta ou .vmod).".to_string();
            cx.notify();
            return;
        };
        let loaded = if path.is_dir() {
            load_mod_directory(&path)
        } else if path.is_file() {
            load_vmod_file(&path)
        } else {
            Err(crate::io::StudioIoError::Message(format!(
                "Caminho '{}' não encontrado.",
                path.display()
            )))
        };
        let prev_tab = self.active_tab;
        let prev_ecs_sub_mode = self.ecs_sub_mode;
        let prev_ecs_source = self.selected_ecs_source.clone();
        let prev_block_name = self
            .project
            .blocks
            .get(self.selected_block_index)
            .map(|b| b.name.clone());
        let prev_biome_name = self
            .project
            .biomes
            .get(self.selected_biome_index)
            .map(|b| b.name.clone());
        let prev_mob_key = sorted_mob_keys(&self.project)
            .get(self.selected_mob_index)
            .cloned();
        let prev_comp_id = self.selected_ecs_component_id.clone();
        let prev_sys_id = self
            .project
            .all_system_catalog()
            .get(self.selected_ecs_system_index)
            .map(|s| s.id.clone());

        match loaded {
            Ok(proj) => {
                let msg = format!(
                    "Recursos recarregados de {} ({} blocos, {} mobs, {} componentes ECS)",
                    path.display(),
                    proj.blocks.len(),
                    proj.mob_definitions.len(),
                    proj.ecs_components.len()
                );
                self.reset_project(proj, msg, window, cx);
                self.active_tab = prev_tab;
                self.ecs_sub_mode = prev_ecs_sub_mode;
                self.selected_ecs_source = prev_ecs_source;
                if let Some(name) = prev_block_name
                    && let Some(idx) = self.project.blocks.iter().position(|b| b.name == name)
                {
                    self.selected_block_index = idx;
                }
                if let Some(name) = prev_biome_name
                    && let Some(idx) = self.project.biomes.iter().position(|b| b.name == name)
                {
                    self.selected_biome_index = idx;
                }
                if let Some(key) = prev_mob_key {
                    let keys = sorted_mob_keys(&self.project);
                    if let Some(idx) = keys.iter().position(|k| k == &key) {
                        self.selected_mob_index = idx;
                    }
                }
                if let Some(comp_id) = prev_comp_id
                    && self.project.ecs_components.iter().any(|c| c.id == comp_id)
                {
                    self.selected_ecs_component_id = Some(comp_id);
                }
                if let Some(sys_id) = prev_sys_id
                    && let Some(idx) = self
                        .project
                        .all_system_catalog()
                        .iter()
                        .position(|s| s.id == sys_id)
                {
                    self.selected_ecs_system_index = idx;
                }
                self.sync_inputs(window, cx);
                self.sync_mob_controls(window, cx);
                self.sync_ecs_component_inputs(window, cx);
                self.sync_ecs_system_inputs(window, cx);
                self.sync_ecs_unified_editor(window, cx);
                self.sync_active_tab_attachments(window, cx);
            }
            Err(err) => {
                self.status_message = format!("Erro ao recarregar do disco: {err}");
            }
        }
        cx.notify();
    }

    fn recompute_project_dirty(&mut self) {
        self.project.dirty = self.any_tab_dirty();
    }

    pub(crate) fn save_collection_item(
        &mut self,
        kind: ListCollectionKind,
        index: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = self.project.source_path.clone().filter(|p| p.is_dir());
        let write_result: Result<String, String> = match kind {
            ListCollectionKind::Blocks => {
                let Some(item) = self.project.blocks.get(index).cloned() else {
                    return;
                };
                if let Some(root) = dir.as_deref() {
                    if let Err(err) =
                        save_single_item(&mut self.project, root, DiskCategory::Block, &item.name)
                    {
                        Err(err.to_string())
                    } else {
                        self.sync_saved_vec_item(&mut self.saved_blocks.clone(), index, item.clone());
                        if let Some(slot) = self.saved_blocks.iter_mut().find(|b| b.name == item.name) {
                            *slot = item.clone();
                        } else {
                            self.saved_blocks.push(item.clone());
                        }
                        Ok(format!("Bloco '{}' salvo", item.name))
                    }
                } else {
                    Ok(format!("Bloco '{}' salvo na memória", item.name))
                }
            }
            ListCollectionKind::Biomes => {
                let Some(item) = self.project.biomes.get(index).cloned() else {
                    return;
                };
                if let Some(root) = dir.as_deref()
                    && let Err(err) =
                        save_single_item(&mut self.project, root, DiskCategory::Biome, &item.name)
                {
                    Err(err.to_string())
                } else {
                    if let Some(slot) = self.saved_biomes.iter_mut().find(|b| b.name == item.name) {
                        *slot = item.clone();
                    } else {
                        self.saved_biomes.push(item.clone());
                    }
                    Ok(format!("Bioma '{}' salvo", item.name))
                }
            }
            ListCollectionKind::WfcPieces => {
                Ok("Salve a área pelo menu dela na lista de estruturas".to_string())
            }
            ListCollectionKind::Structures => {
                let static_len = self.project.static_structures.len();
                if let SelectedStructureKind::Wfc(area_index) = self.structure_kind_at(index) {
                    let Some(item) = self.project.wfc_structures.get(area_index).cloned() else {
                        return;
                    };
                    if let Some(root) = dir.as_deref()
                        && let Err(err) = save_single_item(
                            &mut self.project,
                            root,
                            DiskCategory::Structure,
                            &item.name,
                        )
                    {
                        Err(err.to_string())
                    } else {
                        if let Some(slot) = self
                            .saved_wfc_structures
                            .iter_mut()
                            .find(|saved| saved.name == item.name)
                        {
                            *slot = item.clone();
                        } else {
                            self.saved_wfc_structures.push(item.clone());
                        }
                        Ok(format!("Estrutura '{}' salva", item.name))
                    }
                } else if index < static_len {
                    let item = self.project.static_structures[index].clone();
                    if let Some(root) = dir.as_deref()
                        && let Err(err) = save_single_item(
                            &mut self.project,
                            root,
                            DiskCategory::Structure,
                            &item.name,
                        )
                    {
                        Err(err.to_string())
                    } else {
                        if let Some(slot) = self
                            .saved_static_structures
                            .iter_mut()
                            .find(|s| s.name == item.name)
                        {
                            *slot = item.clone();
                        } else {
                            self.saved_static_structures.push(item.clone());
                        }
                        Ok(format!("Estrutura '{}' salva", item.name))
                    }
                } else {
                    let proc_idx = index - static_len;
                    let Some(item) = self.project.procedural_structures.get(proc_idx).cloned() else {
                        return;
                    };
                    if let Some(root) = dir.as_deref()
                        && let Err(err) = save_single_item(
                            &mut self.project,
                            root,
                            DiskCategory::Structure,
                            &item.name,
                        )
                    {
                        Err(err.to_string())
                    } else {
                        if let Some(slot) = self
                            .saved_procedural_structures
                            .iter_mut()
                            .find(|s| s.name == item.name)
                        {
                            *slot = item.clone();
                        } else {
                            self.saved_procedural_structures.push(item.clone());
                        }
                        Ok(format!("Estrutura '{}' salva", item.name))
                    }
                }
            }
            ListCollectionKind::Mobs => {
                let keys = sorted_mob_keys(&self.project);
                let Some(key) = keys.get(index).cloned() else {
                    return;
                };
                let Some(json) = self.project.mob_definitions.get(&key).cloned() else {
                    return;
                };
                if let Some(root) = dir.as_deref()
                    && let Err(err) =
                        save_single_item(&mut self.project, root, DiskCategory::Mob, &key)
                {
                    Err(err.to_string())
                } else {
                    self.saved_mob_definitions.insert(key.clone(), json);
                    Ok(format!("Mob '{}' salvo", key))
                }
            }
            ListCollectionKind::Vegetation => {
                match self.save_vegetation_item(index, dir.as_deref()) {
                    Some(result) => result,
                    None => return,
                }
            }
            ListCollectionKind::Sounds => match self.save_audio_item(index, dir.as_deref()) {
                Some(result) => result,
                None => return,
            },
            ListCollectionKind::EcsComponents => {
                let Some(id) = self.selected_ecs_component_id.clone() else {
                    return;
                };
                let Some(comp) = self
                    .project
                    .ecs_components
                    .iter()
                    .find(|c| c.id == id)
                    .cloned()
                else {
                    return;
                };
                let written = dir.as_deref().map_or(Ok(()), |root| {
                    save_single_ecs_component_file(root, &comp).map_err(|err| err.to_string())?;
                    self.write_ecs_sources(root)
                });
                if let Err(err) = written {
                    Err(err)
                } else {
                    if let Some(slot) = self
                        .saved_ecs_components
                        .iter_mut()
                        .find(|c| c.id == comp.id)
                    {
                        *slot = comp.clone();
                    } else {
                        self.saved_ecs_components.push(comp.clone());
                    }
                    Ok(format!("Componente '{}' salvo", comp.id))
                }
            }
            ListCollectionKind::EcsSystems => {
                let Some(sys) = self.project.ecs_systems.get(index).cloned() else {
                    return;
                };
                let written = dir.as_deref().map_or(Ok(()), |root| {
                    save_single_ecs_system_file(root, &sys).map_err(|err| err.to_string())?;
                    self.write_ecs_sources(root)
                });
                if let Err(err) = written {
                    Err(err)
                } else {
                    if let Some(slot) = self.saved_ecs_systems.iter_mut().find(|s| s.id == sys.id) {
                        *slot = sys.clone();
                    } else {
                        self.saved_ecs_systems.push(sys.clone());
                    }
                    Ok(format!("Sistema '{}' salvo", sys.id))
                }
            }
            ListCollectionKind::EcsSources => dir
                .as_deref()
                .map_or(Ok(()), |root| self.write_ecs_sources(root))
                .map(|()| "Arquivos ECS salvos".to_string()),
            ListCollectionKind::Scripts => {
                if self.script_editor_mode == ScriptEditorMode::WorldgenSlang {
                    let Some(script) = self.project.worldgen_scripts.get(index).cloned() else {
                        return;
                    };
                    if let Some(root) = dir.as_deref()
                        && let Err(err) = save_single_item(
                            &mut self.project,
                            root,
                            DiskCategory::WorldgenScript,
                            &script.name,
                        )
                    {
                        Err(err.to_string())
                    } else {
                        if let Some(slot) = self
                            .saved_worldgen_scripts
                            .iter_mut()
                            .find(|s| s.name == script.name)
                        {
                            *slot = script.clone();
                        } else {
                            self.saved_worldgen_scripts.push(script.clone());
                        }
                        Ok(format!("Script '{}' salvo", script.name))
                    }
                } else {
                    let Some(script) = self.project.scripts.get(index).cloned() else {
                        return;
                    };
                    if let Some(root) = dir.as_deref()
                        && let Err(err) = save_single_item(
                            &mut self.project,
                            root,
                            DiskCategory::Script,
                            &script.name,
                        )
                    {
                        Err(err.to_string())
                    } else {
                        if let Some(slot) = self
                            .saved_scripts
                            .iter_mut()
                            .find(|s| s.name == script.name)
                        {
                            *slot = script.clone();
                        } else {
                            self.saved_scripts.push(script.clone());
                        }
                        Ok(format!("Script '{}' salvo", script.name))
                    }
                }
            }
        };

        match write_result {
            Ok(msg) => {
                self.unsaved_memory_items |= dir.is_none();
                self.recompute_project_dirty();
                self.revalidate();
                self.status_message = msg;
            }
            Err(err) => {
                self.status_message = format!("Erro ao salvar item: {err}");
            }
        }
        cx.notify();
    }

    fn sync_saved_vec_item<T>(&self, _vec: &mut Vec<T>, _index: usize, _item: T) {}

    pub(crate) fn revert_collection_item(
        &mut self,
        kind: ListCollectionKind,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            ListCollectionKind::Vegetation => self.revert_vegetation_item(index, window, cx),
            ListCollectionKind::Sounds => self.revert_audio_item(index, cx),
            ListCollectionKind::Mobs => {
                let keys = sorted_mob_keys(&self.project);
                let Some(key) = keys.get(index).cloned() else {
                    return;
                };
                if let Some(saved_json) = self.saved_mob_definitions.get(&key).cloned() {
                    self.project.mob_definitions.insert(key.clone(), saved_json);
                    self.status_message = format!("Alterações do mob '{key}' desfeitas");
                } else {
                    self.project.mob_definitions.remove(&key);
                    self.selected_mob_index = self
                        .selected_mob_index
                        .min(self.project.mob_definitions.len().saturating_sub(1));
                    self.status_message = format!("Mob não salvo '{key}' removido");
                }
                self.mob_preview_dirty = true;
                self.sync_mob_controls(window, cx);
                self.sync_active_tab_attachments(window, cx);
            }
            ListCollectionKind::Blocks => {
                let Some(name) = self.project.blocks.get(index).map(|b| b.name.clone()) else {
                    return;
                };
                if let Some(saved) = self.saved_blocks.iter().find(|b| b.name == name).cloned() {
                    self.project.blocks[index] = saved;
                    self.status_message = format!("Alterações do bloco '{name}' desfeitas");
                } else {
                    self.project.blocks.remove(index);
                    self.selected_block_index = self
                        .selected_block_index
                        .min(self.project.blocks.len().saturating_sub(1));
                    self.status_message = format!("Bloco não salvo '{name}' removido");
                }
                self.block_preview_dirty = true;
                self.thumbnails_dirty = true;
                self.sync_block_controls(window, cx);
            }
            ListCollectionKind::Biomes => {
                let Some(name) = self.project.biomes.get(index).map(|b| b.name.clone()) else {
                    return;
                };
                if let Some(saved) = self.saved_biomes.iter().find(|b| b.name == name).cloned() {
                    self.project.biomes[index] = saved;
                    self.status_message = format!("Alterações do bioma '{name}' desfeitas");
                } else {
                    self.project.biomes.remove(index);
                    self.selected_biome_index = self
                        .selected_biome_index
                        .min(self.project.biomes.len().saturating_sub(1));
                    self.status_message = format!("Bioma não salvo '{name}' removido");
                }
                self.mark_biome_visuals_dirty();
                self.sync_inputs(window, cx);
                self.sync_biome_dynamic_inputs(window, cx);
            }
            ListCollectionKind::EcsComponents => {
                let Some(id) = self.selected_ecs_component_id.clone() else {
                    return;
                };
                let module = self
                    .project
                    .ecs_components
                    .iter()
                    .find(|component| component.id == id)
                    .map(component_module_name);
                if let Some(saved) = self.saved_ecs_components.iter().find(|c| c.id == id).cloned() {
                    if let Some(slot) = self.project.ecs_components.iter_mut().find(|c| c.id == id) {
                        *slot = saved;
                    }
                    self.status_message = format!("Alterações do componente '{id}' desfeitas");
                } else {
                    self.project.ecs_components.retain(|c| c.id != id);
                    self.selected_ecs_component_id =
                        self.project.ecs_components.first().map(|c| c.id.clone());
                    self.status_message = format!("Componente não salvo '{id}' removido");
                }
                if let Some(module) = module {
                    self.restore_saved_ecs_source(&module);
                }
                self.sync_ecs_component_inputs(window, cx);
            }
            ListCollectionKind::EcsSystems => {
                let Some(id) = self.project.ecs_systems.get(index).map(|s| s.id.clone()) else {
                    return;
                };
                let module = system_module_name(&self.project.ecs_systems[index]);
                if let Some(saved) = self.saved_ecs_systems.iter().find(|s| s.id == id).cloned() {
                    self.project.ecs_systems[index] = saved;
                    self.status_message = format!("Alterações do sistema '{id}' desfeitas");
                } else {
                    self.project.ecs_systems.remove(index);
                    self.selected_ecs_system_index = self
                        .selected_ecs_system_index
                        .min(self.project.ecs_systems.len().saturating_sub(1));
                    self.status_message = format!("Sistema não salvo '{id}' removido");
                }
                self.restore_saved_ecs_source(&module);
                self.sync_ecs_system_inputs(window, cx);
                self.sync_ecs_unified_editor(window, cx);
            }
            ListCollectionKind::EcsSources => {
                if let Some(name) = self.ecs_source_names().get(index).cloned() {
                    self.restore_saved_ecs_source(&name);
                    self.status_message = format!("Alterações de ecs/{name}.rs desfeitas");
                    self.sync_ecs_unified_editor(window, cx);
                }
            }
            ListCollectionKind::WfcPieces => {
                self.status_message =
                    "Desfaça as alterações pelo menu da área na lista de estruturas".to_string();
                cx.notify();
                return;
            }
            ListCollectionKind::Structures => {
                let static_len = self.project.static_structures.len();
                if let SelectedStructureKind::Wfc(area_index) = self.structure_kind_at(index) {
                    let Some(name) = self
                        .project
                        .wfc_structures
                        .get(area_index)
                        .map(|area| area.name.clone())
                    else {
                        return;
                    };
                    if let Some(saved) = self
                        .saved_wfc_structures
                        .iter()
                        .find(|saved| saved.name == name)
                        .cloned()
                    {
                        self.project.wfc_structures[area_index] = saved;
                        self.select_wfc_structure(area_index, window, cx);
                        self.status_message = format!("Alterações de '{name}' desfeitas");
                    } else {
                        self.project.wfc_structures.remove(area_index);
                        self.select_static_structure(0, window, cx);
                        self.status_message = format!("Estrutura não salva '{name}' removida");
                    }
                } else if index < static_len {
                    let name = self.project.static_structures[index].name.clone();
                    if let Some(saved) = self
                        .saved_static_structures
                        .iter()
                        .find(|s| s.name == name)
                        .cloned()
                    {
                        self.project.static_structures[index] = saved;
                        self.status_message = format!("Alterações de '{name}' desfeitas");
                    } else if static_len > 1 {
                        self.project.static_structures.remove(index);
                        self.selected_structure_index = self
                            .selected_structure_index
                            .min(self.project.static_structures.len().saturating_sub(1));
                        self.selected_structure =
                            SelectedStructureKind::Static(self.selected_structure_index);
                        self.status_message = format!("Estrutura não salva '{name}' removida");
                    }
                    self.structure_preview_dirty = true;
                    self.thumbnails_dirty = true;
                    self.sync_inputs(window, cx);
                } else {
                    let proc_idx = index - static_len;
                    let Some(name) = self
                        .project
                        .procedural_structures
                        .get(proc_idx)
                        .map(|s| s.name.clone())
                    else {
                        return;
                    };
                    if let Some(saved) = self
                        .saved_procedural_structures
                        .iter()
                        .find(|s| s.name == name)
                        .cloned()
                    {
                        self.project.procedural_structures[proc_idx] = saved;
                        self.status_message = format!("Alterações de '{name}' desfeitas");
                    } else {
                        self.project.procedural_structures.remove(proc_idx);
                        self.selected_structure = SelectedStructureKind::Static(0);
                        self.sim_canvas = None;
                        self.status_message = format!("Estrutura não salva '{name}' removida");
                    }
                    self.structure_preview_dirty = true;
                    self.sync_inputs(window, cx);
                }
            }
            ListCollectionKind::Scripts => {
                self.discard_active_tab_edits(window, cx);
                return;
            }
        }
        self.recompute_project_dirty();
        self.revalidate();
        cx.notify();
    }

    pub(crate) fn save_project_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dir) = self.project.source_path.clone().filter(|p| p.is_dir()) {
            self.save_project_to_directory(&dir, window, cx);
        } else {
            self.save_project_as_action(window, cx);
        }
    }

    pub(crate) fn save_project_to_directory(
        &mut self,
        dir: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_current_source = self.project.source_path.as_deref() == Some(dir);
        let conflicts = if is_current_source {
            self.pull_external_ecs_edits()
        } else {
            Vec::new()
        };
        let saved = match save_mod_directory(&mut self.project, dir) {
            Ok(()) => {
                self.project.source_path = Some(dir.to_path_buf());
                self.record_ecs_sources_written();
                if is_current_source {
                    self.remove_replaced_ecs_schemas(dir);
                }
                self.sync_all_saved_snapshots();
                self.sync_ecs_unified_editor(window, cx);
                self.status_message = format!(
                    "Mod salvo em {}{}",
                    dir.display(),
                    replaced_on_disk_note(&conflicts)
                );
                true
            }
            Err(err) => {
                self.status_message = format!("Erro ao salvar: {err}");
                false
            }
        };
        cx.notify();
        saved
    }

    fn save_project_as_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            if let Some(handle) = rfd::AsyncFileDialog::new().pick_folder().await {
                let dir = handle.path().to_path_buf();
                let _ = this.update_in(cx, |this, window, cx| {
                    this.save_project_to_directory(&dir, window, cx);
                });
            }
        })
        .detach();
    }

    fn export_vmod_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let manifest = &self.project.manifest;
        let library_directory = self
            .library_directory
            .as_ref()
            .map(|directory| std::path::absolute(directory).unwrap_or_else(|_| directory.clone()));
        let default_name = if library_directory.is_some() {
            export_file_name(&manifest.id, &manifest.version)
        } else {
            format!("{}.vmod", manifest.id)
        };
        cx.spawn_in(window, async move |this, cx| {
            let mut dialog = rfd::AsyncFileDialog::new()
                .set_file_name(&default_name)
                .add_filter("Vox Mod", &["vmod"]);
            if let Some(directory) = library_directory {
                dialog = dialog.set_directory(directory);
            }
            if let Some(handle) = dialog.save_file().await {
                let path = handle.path().to_path_buf();
                let _ = this.update_in(cx, |this, _, cx| {
                    match export_vmod_file(&this.project, &path) {
                        Ok(()) => {
                            if this.project.source_path.as_deref() == Some(path.as_path()) {
                                this.sync_all_saved_snapshots();
                            }
                            this.status_message = format!("Exportado .vmod em {}", path.display());
                        }
                        Err(err) => {
                            this.status_message = format!("Erro ao exportar .vmod: {err}");
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn active_disk_category(&self) -> Option<DiskCategory> {
        match self.active_tab {
            StudioTab::Blocks => Some(DiskCategory::Block),
            StudioTab::Biomes => Some(DiskCategory::Biome),
            StudioTab::Structures => Some(DiskCategory::Structure),
            StudioTab::Mobs => Some(DiskCategory::Mob),
            StudioTab::Vegetation => Some(DiskCategory::Vegetation),
            StudioTab::Ores => Some(DiskCategory::Ore),
            StudioTab::Audio => Some(DiskCategory::Sound),
            StudioTab::Scripts if self.script_editor_mode == ScriptEditorMode::WorldgenSlang => {
                Some(DiskCategory::WorldgenScript)
            }
            StudioTab::Scripts => Some(DiskCategory::Script),
            StudioTab::Ecs | StudioTab::WorldgenGraphs | StudioTab::Manifest => None,
        }
    }

    fn discard_active_tab_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.item_rename_origin = None;
        if let Some(collection) = folder_collection_of_tab(self.active_tab) {
            let saved = self.saved_folders.collection(collection).clone();
            *self.project.folders.collection_mut(collection) = saved;
        }
        if let Some(category) = self.active_disk_category() {
            self.project.disk_index.discard_renames(category);
        }
        match self.active_tab {
            StudioTab::Blocks => self.discard_blocks_edits(window, cx),
            StudioTab::Biomes => self.discard_biomes_edits(window, cx),
            StudioTab::Structures => self.discard_structures_edits(window, cx),
            StudioTab::Vegetation => self.discard_vegetation_edits(window, cx),
            StudioTab::Ores => self.discard_ore_edits(window, cx),
            StudioTab::Audio => self.discard_audio_edits(cx),
            StudioTab::Mobs => {
                self.project.mob_definitions = self.saved_mob_definitions.clone();
                self.project.mob_rigs = self.saved_mob_rigs.clone();
                self.project.blockbench_models = self.saved_blockbench_models.clone();
                self.selected_mob_index = 0;
                self.mob_preview_dirty = true;
                self.refresh_mob_rig_select_items(window, cx);
                self.revalidate();
                self.status_message = "Edições de mobs descartadas".to_string();
                cx.notify();
            }
            StudioTab::Ecs => {
                self.project.ecs_components = self.saved_ecs_components.clone();
                self.project.ecs_systems = self.saved_ecs_systems.clone();
                self.project.ecs_scripts = self.saved_ecs_scripts.clone();
                self.selected_ecs_system_index = 0;
                self.selected_ecs_component_id =
                    self.project.ecs_components.first().map(|comp| comp.id.clone());
                self.sync_ecs_component_inputs(window, cx);
                self.sync_ecs_system_inputs(window, cx);
                self.sync_ecs_unified_editor(window, cx);
                self.revalidate();
                self.status_message = "Edições ECS descartadas".to_string();
                cx.notify();
            }
            StudioTab::Scripts => {
                if self.script_editor_mode == ScriptEditorMode::WorldgenSlang {
                    self.discard_worldgen_scripts_edits(window, cx);
                } else {
                    self.discard_script_edits(window, cx);
                }
            }
            StudioTab::WorldgenGraphs => {
                self.status_message = "Use Ctrl+Z ou reabra o grafo para descartar".to_string();
                cx.notify();
            }
            StudioTab::Manifest => {
                self.project.manifest = self.saved_manifest.clone();
                self.sync_inputs(window, cx);
                self.revalidate();
                self.status_message = "Edições do manifesto descartadas".to_string();
                cx.notify();
            }
        }
    }

    fn handle_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.drag_mode {
            DragMode::ResizeNavPanel => {
                let delta = f32::from(event.position.x) - self.resize_drag_start_pos;
                self.layout_prefs.nav_width = (self.resize_drag_start_size + delta).clamp(
                    crate::ui::theme::NAV_MIN_WIDTH,
                    crate::ui::theme::NAV_MAX_WIDTH,
                );
                cx.notify();
            }
            DragMode::ResizeInspectorPanel => {
                let delta = self.resize_drag_start_pos - f32::from(event.position.x);
                self.layout_prefs.inspector_width = (self.resize_drag_start_size + delta).clamp(
                    crate::ui::theme::INSPECTOR_MIN_WIDTH,
                    crate::ui::theme::INSPECTOR_MAX_WIDTH,
                );
                cx.notify();
            }
            DragMode::ResizeBottomDock => {
                let delta = self.resize_drag_start_pos - f32::from(event.position.y);
                let max_h = (f32::from(window.viewport_size().height)
                    * crate::ui::theme::DOCK_MAX_HEIGHT_RATIO)
                    .max(crate::ui::theme::DOCK_MIN_HEIGHT);
                self.layout_prefs.dock_height = (self.resize_drag_start_size + delta)
                    .clamp(crate::ui::theme::DOCK_MIN_HEIGHT, max_h);
                cx.notify();
            }
            DragMode::ScrubNumberField {
                target,
                start_x,
                start_value,
            } => {
                let field = self.number_field_ref(target);
                let fine_factor = if event.modifiers.shift { 0.1 } else { 1.0 };
                let step = field.step.max(0.0001) * fine_factor;
                let delta_px = f32::from(event.position.x) - start_x;
                let new_val = (start_value + (delta_px / 4.0) * step).clamp(field.min, field.max);
                self.apply_number_field_value(target, new_val, window, cx);
            }
            _ => {}
        }
    }

    fn handle_global_mouse_up(&mut self, cx: &mut Context<Self>) {
        match self.drag_mode {
            DragMode::ResizeNavPanel
            | DragMode::ResizeInspectorPanel
            | DragMode::ResizeBottomDock => {
                self.drag_mode = DragMode::None;
                save_layout_prefs(&self.layout_prefs);
                cx.notify();
            }
            DragMode::ScrubNumberField { .. } => {
                self.drag_mode = DragMode::None;
                cx.notify();
            }
            _ => {}
        }
    }

    fn handle_global_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;

        if key.eq_ignore_ascii_case("escape") {
            if self.active_popover.is_some() || self.list_context_menu.is_some() {
                self.active_popover = None;
                self.list_context_menu = None;
                cx.notify();
                return;
            }
            if self.gameplay_mode {
                self.disable_gameplay_mode(cx);
                return;
            }
        }

        if ctrl && event.keystroke.modifiers.shift && key.eq_ignore_ascii_case("r") {
            self.reload_project_from_disk(window, cx);
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("s") {
            self.save_project_action(window, cx);
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("f") {
            match self.active_tab {
                StudioTab::Blocks => self.block_filter_input.read(cx).focus_handle(cx).focus(window, cx),
                StudioTab::Biomes => self.biome_filter_input.read(cx).focus_handle(cx).focus(window, cx),
                StudioTab::Structures => self.structure_filter_input.read(cx).focus_handle(cx).focus(window, cx),
                StudioTab::Mobs => self.mob_filter_input.read(cx).focus_handle(cx).focus(window, cx),
                StudioTab::Vegetation => self.focus_vegetation_filter(window, cx),
                StudioTab::Ores => self.focus_ore_filter(window, cx),
                StudioTab::Audio => self.focus_audio_filter(window, cx),
                StudioTab::Ecs => {
                    let filter_input = match self.ecs_sub_mode {
                        0 => &self.ecs_component_filter_input,
                        1 => &self.ecs_system_filter_input,
                        _ => &self.ecs_source_filter_input,
                    };
                    filter_input.read(cx).focus_handle(cx).focus(window, cx);
                }
                StudioTab::Scripts => self.script_filter_input.read(cx).focus_handle(cx).focus(window, cx),
                StudioTab::WorldgenGraphs => self.graph_filter_input.read(cx).focus_handle(cx).focus(window, cx),
                StudioTab::Manifest => {}
            }
            return;
        }

        if self.active_tab == StudioTab::Structures {
            if ctrl && event.keystroke.modifiers.shift && key.eq_ignore_ascii_case("z") {
                if let SelectedStructureKind::Static(idx) = self.selected_structure
                    && let Some(st) = self.project.static_structures.get_mut(idx)
                    && self.structure_history.redo(&mut st.voxels)
                {
                    self.mark_project_dirty();
                    self.structure_preview_dirty = true;
                    cx.notify();
                }
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("z") {
                if let SelectedStructureKind::Static(idx) = self.selected_structure
                    && let Some(st) = self.project.static_structures.get_mut(idx)
                    && self.structure_history.undo(&mut st.voxels)
                {
                    self.mark_project_dirty();
                    self.structure_preview_dirty = true;
                    cx.notify();
                }
                return;
            }
        }

        if self.active_tab == StudioTab::WorldgenGraphs {
            if key.eq_ignore_ascii_case("escape") {
                self.graph_quick_add_menu = None;
                self.graph_pending_pin = None;
                self.graph_selection_box = None;
                if self.drag_mode == DragMode::BoxSelectGraphNodes {
                    self.drag_mode = DragMode::None;
                }
                cx.notify();
                return;
            }
            if key.eq_ignore_ascii_case("enter")
                && let Some(menu) = self.graph_quick_add_menu
            {
                let filter = self
                    .graph_quick_add_filter_input
                    .read(cx)
                    .value()
                    .to_string();
                if let Some((_, kind, _)) =
                    filtered_quick_add_node_kinds(menu.pending_pin, &filter).first()
                {
                    self.spawn_graph_node_from_quick_menu(*kind, window, cx);
                }
                return;
            }
            let quick_menu_focused = self
                .graph_quick_add_filter_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            let any_slider_focused = self.is_any_graph_slider_input_focused(window, cx);
            if !quick_menu_focused && !any_slider_focused {
                if ctrl && key.eq_ignore_ascii_case("c") {
                    self.copy_selected_graph_nodes();
                    cx.notify();
                } else if ctrl && key.eq_ignore_ascii_case("v") {
                    self.paste_graph_nodes(window, cx);
                } else if ctrl && key.eq_ignore_ascii_case("d") {
                    self.duplicate_selected_graph_nodes(window, cx);
                } else if key.eq_ignore_ascii_case("delete") || key.eq_ignore_ascii_case("backspace") {
                    self.delete_selected_graph_nodes(window, cx);
                }
            }
        }
    }

    fn render_active_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(menu) = self.list_context_menu.clone() {
            let popup = div()
                .id("list-context-menu-popup")
                .absolute()
                .left(menu.pos.x)
                .top(menu.pos.y)
                .w(px(200.0))
                .p(px(crate::ui::theme::SPACE_1))
                .rounded(px(crate::ui::theme::RADIUS_PANEL))
                .bg(crate::ui::theme::studio_surface())
                .border_1()
                .border_color(crate::ui::theme::studio_border())
                .shadow_md()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(menu.kind != ListCollectionKind::WfcPieces, |el| {
                    el
                        .child(
                            Button::new("ctx-save-item")
                                .ghost()
                                .label("Salvar item")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.list_context_menu = None;
                                    this.save_collection_item(menu.kind, menu.index, window, cx);
                                })),
                        )
                        .child(
                            Button::new("ctx-revert-item")
                                .ghost()
                                .label("Desfazer alterações")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.list_context_menu = None;
                                    this.revert_collection_item(menu.kind, menu.index, window, cx);
                                })),
                        )
                        .child(div().h(px(1.0)).my(px(2.0)).bg(crate::ui::theme::studio_border()))
                })
                .children(self.render_move_menu_items(&menu, cx))
                .child(
                    Button::new("ctx-dup")
                        .ghost()
                        .label("Duplicar")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.list_context_menu = None;
                            this.duplicate_collection_item(menu.kind, menu.index, window, cx);
                        })),
                )
                .child(
                    Button::new("ctx-del")
                        .ghost()
                        .label("Excluir")
                        .text_color(crate::ui::theme::studio_danger())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.list_context_menu = None;
                            this.delete_collection_item(menu.kind, menu.index, window, cx);
                        })),
                );

            return Some(
                div()
                    .id("overlay-backdrop")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.list_context_menu = None;
                            cx.notify();
                        }),
                    )
                    .child(popup)
                    .into_any_element(),
            );
        }

        let popover = self.active_popover.clone()?;
        let popup_element: AnyElement = match popover {
            ActivePopover::FileMenu => div()
                .id("file-menu-popover")
                .absolute()
                .left(px(crate::ui::theme::SPACE_2))
                .top(px(crate::ui::theme::TOP_BAR_HEIGHT))
                .w(px(210.0))
                .p(px(crate::ui::theme::SPACE_1))
                .rounded(px(crate::ui::theme::RADIUS_PANEL))
                .bg(crate::ui::theme::studio_surface())
                .border_1()
                .border_color(crate::ui::theme::studio_border())
                .shadow_md()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Button::new("fm-new")
                        .ghost()
                        .label("Novo Mod")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.active_popover = None;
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
                    Button::new("fm-open-dir")
                        .ghost()
                        .label("Abrir Pasta…")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.active_popover = None;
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
                                                this.reset_project(proj, msg, window, cx);
                                            }
                                            Err(err) => {
                                                this.status_message =
                                                    format!("Erro ao abrir pasta: {err}");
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
                    Button::new("fm-open-vmod")
                        .ghost()
                        .label("Abrir .vmod…")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.active_popover = None;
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
                                                this.reset_project(proj, msg, window, cx);
                                            }
                                            Err(err) => {
                                                this.status_message =
                                                    format!("Erro ao abrir .vmod: {err}");
                                            }
                                        }
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        })),
                )
                .child(div().h(px(1.0)).my(px(2.0)).bg(crate::ui::theme::studio_border()))
                .child(
                    Button::new("fm-reload-disk")
                        .ghost()
                        .label("Recarregar do disco (Ctrl+Shift+R)")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.active_popover = None;
                            this.reload_project_from_disk(window, cx);
                        })),
                )
                .child(div().h(px(1.0)).my(px(2.0)).bg(crate::ui::theme::studio_border()))
                .child(
                    Button::new("fm-save")
                        .ghost()
                        .label("Salvar (Ctrl+S)")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.active_popover = None;
                            this.save_project_action(window, cx);
                        })),
                )
                .child(
                    Button::new("fm-save-as")
                        .ghost()
                        .label("Salvar Pasta como…")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.active_popover = None;
                            this.save_project_as_action(window, cx);
                        })),
                )
                .child(div().h(px(1.0)).my(px(2.0)).bg(crate::ui::theme::studio_border()))
                .child(
                    Button::new("fm-discard")
                        .ghost()
                        .label("Descartar alterações")
                        .text_color(crate::ui::theme::studio_danger())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.active_popover = None;
                            this.discard_active_tab_edits(window, cx);
                        })),
                )
                .into_any_element(),

            ActivePopover::NumberFieldConfig { target, pos } => {
                let field = self.number_field_ref(target);
                div()
                    .id("number-field-config-popover")
                    .absolute()
                    .left((pos.x - px(180.0)).max(px(8.0)))
                    .top(pos.y + px(8.0))
                    .w(px(220.0))
                    .p(px(crate::ui::theme::SPACE_2))
                    .rounded(px(crate::ui::theme::RADIUS_PANEL))
                    .bg(crate::ui::theme::studio_surface())
                    .border_1()
                    .border_color(crate::ui::theme::studio_border())
                    .shadow_md()
                    .flex()
                    .flex_col()
                    .gap(px(crate::ui::theme::SPACE_2))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::ui::theme::studio_text())
                            .child("Limites do campo"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(crate::ui::theme::SPACE_1))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Mín"))
                                    .child(Input::new(&field.min_input)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Máx"))
                                    .child(Input::new(&field.max_input)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Passo"))
                                    .child(Input::new(&field.step_input)),
                            ),
                    )
                    .into_any_element()
            }

            ActivePopover::AddBlockMenu { pos } => render_preset_popover_menu(
                "add-block-popover",
                "Adicionar bloco por preset",
                pos,
                BLOCK_PRESETS,
                |this, kind, window, cx| {
                    this.active_popover = None;
                    this.add_block_from_preset(kind, window, cx);
                },
                cx,
            ),

            ActivePopover::AddMobMenu { pos } => render_preset_popover_menu(
                "add-mob-popover",
                "Adicionar mob por preset",
                pos,
                MOB_PRESETS,
                |this, kind, window, cx| {
                    this.active_popover = None;
                    this.add_mob_from_preset(kind, window, cx);
                },
                cx,
            ),

            ActivePopover::AddVegetationMenu { pos } => render_preset_popover_menu(
                "add-vegetation-popover",
                "Adicionar espécie por preset",
                pos,
                VEGETATION_PRESETS,
                |this, kind, window, cx| {
                    this.active_popover = None;
                    this.add_vegetation_from_preset(kind, window, cx);
                },
                cx,
            ),

            ActivePopover::AddStructureMenu { pos } => render_preset_popover_menu(
                "add-structure-popover",
                "Adicionar estrutura por preset",
                pos,
                STRUCTURE_PRESETS,
                |this, kind, window, cx| {
                    this.active_popover = None;
                    this.add_structure_from_preset(kind, window, cx);
                },
                cx,
            ),

            ActivePopover::FolderMenu {
                collection,
                folder,
                pos,
            } => self.render_folder_menu_popover(collection, folder, pos, window, cx),

            ActivePopover::MoveToFolder {
                collection,
                items,
                pos,
            } => self.render_move_to_folder_popover(collection, items, pos, window, cx),

            ActivePopover::FolderName { purpose, pos, .. } => {
                self.render_folder_name_popover(&purpose, pos, window, cx)
            }

            ActivePopover::AudioChoice { target, pos } => {
                render_audio_choice_popover(self, target, pos, window, cx)
            }

            ActivePopover::BiomeNoiseCamera { pos } => div()
                .id("biome-noise-cam-popover")
                .absolute()
                .left((pos.x - px(200.0)).max(px(8.0)))
                .top(pos.y + px(8.0))
                .w(px(230.0))
                .p(px(crate::ui::theme::SPACE_2))
                .rounded(px(crate::ui::theme::RADIUS_PANEL))
                .bg(crate::ui::theme::studio_surface())
                .border_1()
                .border_color(crate::ui::theme::studio_border())
                .shadow_md()
                .flex()
                .flex_col()
                .gap(px(crate::ui::theme::SPACE_2))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(crate::ui::theme::studio_text())
                        .child("Parâmetros do Preview"),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(crate::ui::theme::SPACE_2))
                        .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Centro X"))
                        .child(div().w(px(110.0)).child(Input::new(&self.noise_cam_x_input))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(crate::ui::theme::SPACE_2))
                        .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Centro Z"))
                        .child(div().w(px(110.0)).child(Input::new(&self.noise_cam_z_input))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(crate::ui::theme::SPACE_2))
                        .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Escala"))
                        .child(div().w(px(110.0)).child(Input::new(&self.noise_scale_input))),
                )
                .into_any_element(),
        };

        Some(
            div()
                .id("overlay-backdrop")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.active_popover = None;
                        cx.notify();
                    }),
                )
                .child(popup_element)
                .into_any_element(),
        )
    }

    pub(crate) fn duplicate_collection_item(
        &mut self,
        kind: ListCollectionKind,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.item_rename_origin = None;
        let source = folder_collection_of(kind).and_then(|collection| {
            collection_item_names(&self.project, collection)
                .into_iter()
                .nth(index)
                .map(|name| (collection, name))
        });
        self.push_item_copy(kind, index, window, cx);
        if let Some((collection, name)) = source {
            let folders = self.project.folders.collection_mut(collection);
            let folder = folders.folder_of(&name).map(str::to_string);
            folders.assign(&format!("{name}_copia"), folder.as_deref());
        }
    }

    fn push_item_copy(
        &mut self,
        kind: ListCollectionKind,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            ListCollectionKind::Blocks => {
                if let Some(src) = self.project.blocks.get(index).cloned() {
                    let mut copy = src;
                    copy.name = format!("{}_copia", copy.name);
                    self.project.blocks.push(copy);
                    self.selected_block_index = self.project.blocks.len() - 1;
                    self.mark_project_dirty();
                    self.block_preview_dirty = true;
                    self.thumbnails_dirty = true;
                    self.sync_block_controls(window, cx);
                    cx.notify();
                }
            }
            ListCollectionKind::Biomes => {
                if let Some(src) = self.project.biomes.get(index).cloned() {
                    let mut copy = src;
                    copy.name = format!("{}_copia", copy.name);
                    self.project.biomes.push(copy);
                    self.selected_biome_index = self.project.biomes.len() - 1;
                    self.mark_project_dirty();
                    self.mark_biome_visuals_dirty();
                    self.sync_inputs(window, cx);
                    self.sync_biome_dynamic_inputs(window, cx);
                    cx.notify();
                }
            }
            ListCollectionKind::WfcPieces => self.duplicate_wfc_piece(index, window, cx),
            ListCollectionKind::Structures => {
                let static_len = self.project.static_structures.len();
                if let SelectedStructureKind::Wfc(area_index) = self.structure_kind_at(index) {
                    if let Some(mut copy) = self.project.wfc_structures.get(area_index).cloned() {
                        copy.name = format!("{}_copia", copy.name);
                        self.project.wfc_structures.push(copy);
                        self.mark_project_dirty();
                        self.select_wfc_structure(
                            self.project.wfc_structures.len() - 1,
                            window,
                            cx,
                        );
                    }
                } else if index < static_len {
                    if let Some(src) = self.project.static_structures.get(index).cloned() {
                        let mut copy = src;
                        copy.name = format!("{}_copia", copy.name);
                        self.project.static_structures.push(copy);
                        let new_idx = self.project.static_structures.len() - 1;
                        self.selected_structure_index = new_idx;
                        self.selected_structure = SelectedStructureKind::Static(new_idx);
                        self.sim_canvas = None;
                        self.mark_project_dirty();
                        self.structure_preview_dirty = true;
                        self.thumbnails_dirty = true;
                        self.sync_inputs(window, cx);
                        cx.notify();
                    }
                } else {
                    let proc_idx = index - static_len;
                    if let Some(src) = self.project.procedural_structures.get(proc_idx).cloned() {
                        let mut copy = src;
                        copy.name = format!("{}_copia", copy.name);
                        self.project.procedural_structures.push(copy);
                        let new_idx = self.project.procedural_structures.len() - 1;
                        self.selected_structure = SelectedStructureKind::Procedural(new_idx);
                        self.sim_canvas = None;
                        self.mark_project_dirty();
                        self.sync_inputs(window, cx);
                        cx.notify();
                    }
                }
            }
            ListCollectionKind::Scripts => {
                if self.script_editor_mode == ScriptEditorMode::WorldgenSlang {
                    if let Some(src) = self.project.worldgen_scripts.get(index).cloned() {
                        let mut copy = src;
                        copy.name = format!("{}_copia.slang", copy.name.trim_end_matches(".slang"));
                        self.project.worldgen_scripts.push(copy);
                        self.selected_worldgen_script_index =
                            self.project.worldgen_scripts.len() - 1;
                        self.mark_project_dirty();
                        self.sync_script_editor(window, cx);
                        cx.notify();
                    }
                } else if let Some(src) = self.project.scripts.get(index).cloned() {
                    let mut copy = src;
                    copy.name = format!("{}_copia", copy.name);
                    self.project.scripts.push(copy);
                    self.selected_script_index = self.project.scripts.len() - 1;
                    self.mark_project_dirty();
                    self.sync_script_editor(window, cx);
                    cx.notify();
                }
            }
            ListCollectionKind::Mobs => {
                let keys = sorted_mob_keys(&self.project);
                if let Some(src_key) = keys.get(index)
                    && let Some(src_json) = self.project.mob_definitions.get(src_key).cloned()
                {
                    let copy_key = format!("{src_key}_copia");
                    self.project.mob_definitions.insert(copy_key.clone(), src_json);
                    let updated_keys = sorted_mob_keys(&self.project);
                    self.selected_mob_index = updated_keys
                        .iter()
                        .position(|k| k == &copy_key)
                        .unwrap_or(0);
                    self.mark_project_dirty();
                    self.mob_preview_dirty = true;
                    self.sync_mob_controls(window, cx);
                    cx.notify();
                }
            }
            ListCollectionKind::Vegetation => self.duplicate_vegetation_item(index, window, cx),
            ListCollectionKind::Sounds => self.duplicate_audio_item(index, cx),
            ListCollectionKind::EcsComponents => {
                self.duplicate_selected_ecs_component(window, cx);
            }
            ListCollectionKind::EcsSystems => self.duplicate_ecs_system(index, window, cx),
            ListCollectionKind::EcsSources => {
                if let Some(name) = self.ecs_source_names().get(index).cloned() {
                    self.duplicate_shared_ecs_source(&name, window, cx);
                }
            }
        }
    }

    pub(crate) fn delete_collection_item(
        &mut self,
        kind: ListCollectionKind,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.item_rename_origin = None;
        match kind {
            ListCollectionKind::Blocks => {
                if self.project.blocks.len() > 1 && index < self.project.blocks.len() {
                    self.project.blocks.remove(index);
                    self.selected_block_index = self
                        .selected_block_index
                        .min(self.project.blocks.len().saturating_sub(1));
                    self.mark_project_dirty();
                    self.block_preview_dirty = true;
                    self.thumbnails_dirty = true;
                    self.sync_block_controls(window, cx);
                    cx.notify();
                }
            }
            ListCollectionKind::Biomes => {
                if self.project.biomes.len() > 1 && index < self.project.biomes.len() {
                    self.project.biomes.remove(index);
                    self.selected_biome_index = self
                        .selected_biome_index
                        .min(self.project.biomes.len().saturating_sub(1));
                    self.mark_project_dirty();
                    self.mark_biome_visuals_dirty();
                    self.sync_inputs(window, cx);
                    self.sync_biome_dynamic_inputs(window, cx);
                    cx.notify();
                }
            }
            ListCollectionKind::WfcPieces => self.delete_wfc_piece(index, window, cx),
            ListCollectionKind::Structures => {
                let static_len = self.project.static_structures.len();
                if let SelectedStructureKind::Wfc(area_index) = self.structure_kind_at(index) {
                    if area_index < self.project.wfc_structures.len() {
                        self.project.wfc_structures.remove(area_index);
                        self.mark_project_dirty();
                        if self.project.wfc_structures.is_empty() {
                            self.select_static_structure(0, window, cx);
                        } else {
                            let next_index =
                                area_index.min(self.project.wfc_structures.len() - 1);
                            self.select_wfc_structure(next_index, window, cx);
                        }
                    }
                } else if index < static_len {
                    if static_len > 1 {
                        self.project.static_structures.remove(index);
                        let new_idx = index.min(self.project.static_structures.len() - 1);
                        self.selected_structure_index = new_idx;
                        self.selected_structure = SelectedStructureKind::Static(new_idx);
                        self.sim_canvas = None;
                        self.mark_project_dirty();
                        self.structure_preview_dirty = true;
                        self.thumbnails_dirty = true;
                        self.sync_inputs(window, cx);
                        cx.notify();
                    }
                } else {
                    let proc_idx = index - static_len;
                    if proc_idx < self.project.procedural_structures.len() {
                        self.project.procedural_structures.remove(proc_idx);
                        self.sim_canvas = None;
                        self.selected_structure = SelectedStructureKind::Static(
                            self.selected_structure_index
                                .min(self.project.static_structures.len().saturating_sub(1)),
                        );
                        self.mark_project_dirty();
                        self.structure_preview_dirty = true;
                        self.sync_inputs(window, cx);
                        cx.notify();
                    }
                }
            }
            ListCollectionKind::Scripts => {
                if self.script_editor_mode == ScriptEditorMode::WorldgenSlang {
                    if index < self.project.worldgen_scripts.len() {
                        self.project.worldgen_scripts.remove(index);
                        self.selected_worldgen_script_index = self
                            .selected_worldgen_script_index
                            .min(self.project.worldgen_scripts.len().saturating_sub(1));
                        self.mark_project_dirty();
                        self.sync_script_editor(window, cx);
                        cx.notify();
                    }
                } else if index < self.project.scripts.len() {
                    self.project.scripts.remove(index);
                    self.selected_script_index = self
                        .selected_script_index
                        .min(self.project.scripts.len().saturating_sub(1));
                    self.mark_project_dirty();
                    self.sync_script_editor(window, cx);
                    cx.notify();
                }
            }
            ListCollectionKind::Mobs => {
                let keys = sorted_mob_keys(&self.project);
                if let Some(key) = keys.get(index) {
                    self.project.mob_definitions.remove(key);
                    self.selected_mob_index = self
                        .selected_mob_index
                        .min(self.project.mob_definitions.len().saturating_sub(1));
                    self.mark_project_dirty();
                    self.mob_preview_dirty = true;
                    self.sync_mob_controls(window, cx);
                    cx.notify();
                }
            }
            ListCollectionKind::Vegetation => self.delete_vegetation_item(index, window, cx),
            ListCollectionKind::Sounds => self.delete_audio_item(index, cx),
            ListCollectionKind::EcsComponents => {
                self.delete_selected_ecs_component(window, cx);
            }
            ListCollectionKind::EcsSystems => {
                if index < self.project.ecs_systems.len() {
                    let removed = self.project.ecs_systems.remove(index);
                    self.remove_ecs_source(&system_module_name(&removed));
                    self.selected_ecs_system_index = self
                        .selected_ecs_system_index
                        .min(self.project.ecs_systems.len().saturating_sub(1));
                    self.mark_project_dirty();
                    self.sync_ecs_system_inputs(window, cx);
                    self.sync_ecs_unified_editor(window, cx);
                    cx.notify();
                }
            }
            ListCollectionKind::EcsSources => {
                if let Some(name) = self.ecs_source_names().get(index).cloned() {
                    self.delete_ecs_source(&name, window, cx);
                }
            }
        }
    }
}

impl Render for VoxModStudioApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.schedule_audio_sync(window, cx);
        self.refresh_viewports(window);
        let error_count = self
            .validation_issues
            .iter()
            .filter(|i| i.severity == ValidationSeverity::Error)
            .count();

        let body = match self.active_tab {
            StudioTab::Blocks => render_blocks_tab(self, window, cx).into_any_element(),
            StudioTab::Biomes => render_biomes_tab(self, window, cx).into_any_element(),
            StudioTab::Structures => render_structures_tab(self, window, cx).into_any_element(),
            StudioTab::Mobs => render_mobs_tab(self, window, cx).into_any_element(),
            StudioTab::Vegetation => render_vegetation_tab(self, window, cx).into_any_element(),
            StudioTab::Ores => render_ores_tab(self, window, cx).into_any_element(),
            StudioTab::Audio => render_audio_tab(self, window, cx).into_any_element(),
            StudioTab::Ecs => render_ecs_tab(self, window, cx).into_any_element(),
            StudioTab::Scripts => render_scripts_tab(self, window, cx).into_any_element(),
            StudioTab::WorldgenGraphs => render_graphs_tab(self, window, cx).into_any_element(),
            StudioTab::Manifest => render_manifest_tab(self, window, cx).into_any_element(),
        };

        let mod_badge = format!(
            "{} {}",
            self.project.manifest.id, self.project.manifest.version
        );
        let validation_label = if error_count == 0 {
            "✓ Validação OK".to_string()
        } else {
            format!("✕ {} erro(s)", error_count)
        };
        let validation_color = if error_count == 0 {
            crate::ui::theme::studio_ok()
        } else {
            crate::ui::theme::studio_danger()
        };

        let mut root = div()
            .id("studio-root")
            .relative()
            .track_focus(&self.root_focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_global_key_down(event, window, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.handle_global_mouse_move(event, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.handle_global_mouse_up(cx);
                }),
            )
            .flex()
            .flex_col()
            .size_full()
            .bg(crate::ui::theme::studio_bg())
            .text_color(crate::ui::theme::studio_text())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(crate::ui::theme::TOP_BAR_HEIGHT))
                    .flex_none()
                    .px(px(crate::ui::theme::SPACE_2))
                    .gap(px(crate::ui::theme::SPACE_2))
                    .bg(crate::ui::theme::studio_surface())
                    .border_b_1()
                    .border_color(crate::ui::theme::studio_border())
                    .child(
                        Button::new("btn-file-menu")
                            .label("Arquivo ▾")
                            .h(px(crate::ui::theme::CONTROL_HEIGHT))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.list_context_menu = None;
                                this.active_popover = match this.active_popover {
                                    Some(ActivePopover::FileMenu) => None,
                                    _ => Some(ActivePopover::FileMenu),
                                };
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(crate::ui::theme::studio_text())
                            .px(px(crate::ui::theme::SPACE_1))
                            .child(mod_badge),
                    )
                    .children([
                        (StudioTab::Blocks, "Blocos"),
                        (StudioTab::Biomes, "Biomas"),
                        (StudioTab::Structures, "Estruturas"),
                        (StudioTab::Vegetation, "Vegetação"),
                        (StudioTab::Ores, "Minérios"),
                        (StudioTab::Mobs, "Mobs"),
                        (StudioTab::Audio, "Áudio"),
                        (StudioTab::Ecs, "ECS"),
                        (StudioTab::Scripts, "Scripts"),
                        (StudioTab::WorldgenGraphs, "Grafos"),
                        (StudioTab::Manifest, "Manifesto"),
                    ]
                    .into_iter()
                    .map(|(tab, title)| {
                        let is_active = self.active_tab == tab;
                        let is_dirty = self.is_tab_dirty(tab);
                        let label = if is_dirty {
                            format!("{} •", title)
                        } else {
                            title.to_string()
                        };
                        let tab_id = SharedString::from(format!("top-tab-{:?}", tab));
                        let mut item = div()
                            .id(tab_id)
                            .flex()
                            .items_center()
                            .h(px(crate::ui::theme::TOP_BAR_HEIGHT))
                            .px(px(crate::ui::theme::SPACE_3))
                            .text_sm()
                            .cursor_pointer()
                            .whitespace_nowrap()
                            .child(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.active_tab = tab;
                                this.stop_audio_preview(cx);
                                this.audio_editor.request_sync();
                                if tab == StudioTab::Vegetation {
                                    this.sync_vegetation_controls(window, cx);
                                    this.vegetation_editor.map.invalidate();
                                }
                                if tab == StudioTab::Ores {
                                    this.sync_ore_controls(window, cx);
                                }
                                if tab == StudioTab::Mobs {
                                    this.sync_mob_spawn_controls(window, cx);
                                }
                                if tab != StudioTab::Mobs && this.mob_anim_playing {
                                    this.mob_anim_playing = false;
                                    this.mob_anim_generation =
                                        this.mob_anim_generation.wrapping_add(1);
                                }
                                if tab == StudioTab::Ecs {
                                    this.sync_ecs_component_inputs(window, cx);
                                    this.sync_ecs_system_inputs(window, cx);
                                    this.sync_ecs_unified_editor(window, cx);
                                } else {
                                    this.sync_active_tab_attachments(window, cx);
                                }
                                this.sync_block_choice_selects(window, cx);
                                this.active_popover = None;
                                this.list_context_menu = None;
                                this.block_preview_dirty = true;
                                this.mob_preview_dirty = true;
                                this.structure_preview_dirty = true;
                                this.mark_biome_visuals_dirty();
                                cx.notify();
                            }));
                        if is_active {
                            item = item
                                .text_color(crate::ui::theme::studio_text())
                                .font_weight(FontWeight::SEMIBOLD)
                                .border_b_2()
                                .border_color(crate::ui::theme::studio_accent());
                        } else {
                            item = item
                                .text_color(crate::ui::theme::studio_muted())
                                .hover(|s| s.text_color(crate::ui::theme::studio_text()));
                        }
                        item
                    }))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("top-validation-status")
                            .text_xs()
                            .text_color(validation_color)
                            .px(px(crate::ui::theme::SPACE_2))
                            .cursor_pointer()
                            .child(validation_label)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_tab = StudioTab::Manifest;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("btn-reload-disk")
                            .label("Recarregar")
                            .h(px(crate::ui::theme::CONTROL_HEIGHT))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.reload_project_from_disk(window, cx);
                            })),
                    )
                    .child(
                        Button::new("btn-sdk-docs")
                            .label("Docs SDK")
                            .h(px(crate::ui::theme::CONTROL_HEIGHT))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let section = this.contextual_doc_section();
                                this.open_sdk_docs(section, cx);
                            })),
                    )
                    .child(
                        Button::new("btn-export-vmod")
                            .primary()
                            .label("Exportar .vmod")
                            .h(px(crate::ui::theme::CONTROL_HEIGHT))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.export_vmod_action(window, cx);
                            })),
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
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px(crate::ui::theme::STATUS_BAR_HEIGHT))
                    .flex_none()
                    .px(px(crate::ui::theme::SPACE_2))
                    .border_t_1()
                    .border_color(crate::ui::theme::studio_border())
                    .bg(crate::ui::theme::studio_bg())
                    .text_xs()
                    .text_color(crate::ui::theme::studio_muted())
                    .child(div().truncate().child(self.status_message.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(format!(
                                "Texturas {} · Malhas {} · OpenGL {}",
                                self.project.textures.len(),
                                self.project.vmeshes.len(),
                                if self.gl_renderer.is_some() {
                                    "ativo"
                                } else {
                                    "indisponível"
                                }
                            )),
                    ),
            );

        if let Some(overlay) = self.render_active_overlays(window, cx) {
            root = root.child(overlay);
        }

        root
    }
}

fn subscribe_graph_slider(
    slider: &Entity<gpui_kit::component::slider::SliderState>,
    slot: usize,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> Subscription {
    cx.subscribe_in(
        slider,
        window,
        move |this, _, event: &SliderEvent, window, cx| {
            let raw_val = match event {
                SliderEvent::Change(val) | SliderEvent::Release(val) => val.start(),
            };
            this.apply_graph_slider_value(slot, raw_val, window, cx);
        },
    )
}

fn this_dirty_struct(project: &mut ModProject, preview_dirty: &mut bool) {
    project.dirty = true;
    *preview_dirty = true;
}

fn sanitize_mob_key(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_whitespace() || ch == '-' {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

fn build_mob_rig_select_items(project: &ModProject) -> Vec<SharedString> {
    let mut items = Vec::new();
    for key in project.mob_rigs.keys() {
        items.push(key.clone().into());
    }
    for key in project.blockbench_models.keys() {
        if !project.mob_rigs.contains_key(key) {
            items.push(key.clone().into());
        }
    }
    items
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

fn load_initial_project(arguments: &StudioArguments) -> (ModProject, String) {
    let library_directory = arguments.library_directory.as_deref();
    if arguments.create_new {
        return (
            new_mod_project(library_directory),
            "Novo mod criado".to_string(),
        );
    }
    if let Some(path) = &arguments.mod_path {
        let loaded = if path.is_dir() {
            load_mod_directory(path)
                .map(|project| (project, format!("Mod aberto de {}", path.display())))
        } else {
            load_vmod_file(path)
                .map(|project| (project, format!("Pacote .vmod aberto de {}", path.display())))
        };
        return loaded.unwrap_or_else(|err| {
            (
                new_mod_project(library_directory),
                format!("Erro ao abrir {}: {err}", path.display()),
            )
        });
    }

    let core_candidates = [
        Path::new("mods/core").to_path_buf(),
        Path::new("../../mods/core").to_path_buf(),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../mods/core"),
    ];
    for candidate in core_candidates {
        if candidate.join("mod.json").is_file()
            && let Ok(proj) = load_mod_directory(&candidate)
        {
            return (
                proj,
                format!("Mod 'core' carregado de {}", candidate.display()),
            );
        }
    }

    (
        ModProject::new_starter(),
        "Novo mod inicial criado".to_string(),
    )
}

fn options_with_current(names: &[&str], current: &str) -> Vec<SearchableOption> {
    let missing_current = (!current.is_empty() && !names.contains(&current)).then_some(current);
    missing_current
        .into_iter()
        .chain(names.iter().copied())
        .map(|name| SearchableOption::new(name, name.to_string()))
        .collect()
}

fn layout_prefs_path() -> PathBuf {
    #[cfg(windows)]
    {
        resolve_layout_prefs_path(std::env::var("APPDATA").ok().as_deref(), None, None)
    }
    #[cfg(not(windows))]
    {
        resolve_layout_prefs_path(
            None,
            std::env::var("XDG_CONFIG_HOME").ok().as_deref(),
            std::env::var("HOME").ok().as_deref(),
        )
    }
}

fn resolve_layout_prefs_path(
    appdata: Option<&str>,
    xdg_config_home: Option<&str>,
    home: Option<&str>,
) -> PathBuf {
    if let Some(value) = appdata.filter(|value| !value.is_empty()) {
        return PathBuf::from(value)
            .join("vox-mod-studio")
            .join("layout.json");
    }
    if let Some(value) = xdg_config_home.filter(|value| !value.is_empty()) {
        return PathBuf::from(value)
            .join("vox-mod-studio")
            .join("layout.json");
    }
    if let Some(value) = home.filter(|value| !value.is_empty()) {
        return PathBuf::from(value)
            .join(".config")
            .join("vox-mod-studio")
            .join("layout.json");
    }
    PathBuf::from(".vox-mod-studio-layout.json")
}

fn load_layout_prefs() -> StudioLayoutPrefs {
    let path = layout_prefs_path();
    if let Ok(raw) = std::fs::read_to_string(&path)
        && let Ok(prefs) = serde_json::from_str::<StudioLayoutPrefs>(&raw)
    {
        return prefs;
    }
    StudioLayoutPrefs::default()
}

fn save_layout_prefs(prefs: &StudioLayoutPrefs) {
    let path = layout_prefs_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(prefs) {
        let _ = std::fs::write(path, json);
    }
}

fn render_preset_popover_menu<K: Copy + 'static>(
    id: &'static str,
    header: &'static str,
    pos: Point<Pixels>,
    items: &'static [PresetDescriptor<K>],
    on_select: fn(&mut VoxModStudioApp, K, &mut Window, &mut Context<VoxModStudioApp>),
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    div()
        .id(id)
        .absolute()
        .left(pos.x)
        .top(pos.y)
        .w(px(288.0))
        .p(px(crate::ui::theme::SPACE_1))
        .rounded(px(crate::ui::theme::RADIUS_PANEL))
        .bg(crate::ui::theme::studio_surface())
        .border_1()
        .border_color(crate::ui::theme::studio_border())
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px(px(crate::ui::theme::SPACE_2))
                .py(px(crate::ui::theme::SPACE_1))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(crate::ui::theme::studio_muted())
                .child(header),
        )
        .children(items.iter().enumerate().map(|(index, descriptor)| {
            let kind = descriptor.kind;
            div()
                .id(SharedString::from(format!("{id}-item-{index}")))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .px(px(crate::ui::theme::SPACE_2))
                .py(px(crate::ui::theme::SPACE_1))
                .rounded(px(crate::ui::theme::RADIUS_CONTROL))
                .cursor_pointer()
                .hover(|style| style.bg(crate::ui::theme::studio_raised()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_select(this, kind, window, cx);
                }))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(crate::ui::theme::studio_text())
                        .child(descriptor.title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(crate::ui::theme::studio_muted())
                        .child(descriptor.description),
                )
        }))
        .into_any_element()
}
