use std::collections::BTreeMap;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::*;
use vox_vpack::{MAX_STRUCTURE_EXTENT_XZ, MAX_STRUCTURE_EXTENT_Y, WfcFaces, WfcPiece, WfcTerrain};

use crate::gl_renderer::OrbitCamera;
use crate::model::{StaticStructureAsset, strip_mod_prefix};
use crate::presets::{build_wfc_area_preset, next_unique_name};
use crate::ui::app_shell::{SelectedStructureKind, VoxModStudioApp};
use crate::ui::controls::{SearchableOption, create_searchable_select, sync_searchable_select};
use crate::wfc_structure::{
    WfcPreview, WfcPreviewSource, WfcSeedReport, WfcStructureAsset, connection_warnings,
    format_layer_range, parse_label_list, parse_layer_range,
};

const SEED_TEST_COUNT: u32 = 20;
const FREE_SPACE_LABEL: &str = "Espaço livre (não altera o terreno)";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum WfcField {
    PieceSize(usize),
    Grid(usize),
    Anchor(usize),
    Attempts,
    Border(usize),
    Passages,
    Oriented,
    PieceWeight,
    PieceMinimum,
    PieceMaximum,
    PieceLayers,
    PieceFace(usize),
    PieceFilter,
    Seed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WfcStatus {
    Idle,
    Working(String),
    Ready(String),
    Failed(String),
}

pub(crate) struct WfcEditorState {
    pub(crate) selected_piece: usize,
    pub(crate) status: WfcStatus,
    pub(crate) piece_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    pub(crate) mesh_revision: u64,
    inputs: BTreeMap<WfcField, Entity<InputState>>,
    request_generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl WfcEditorState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<VoxModStudioApp>) -> Self {
        let mut inputs = BTreeMap::new();
        let mut subscriptions = Vec::new();
        for field in WfcField::all() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(field.placeholder()));
            subscriptions.push(
                cx.subscribe(&input, move |this, state, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = state.read(cx).value().to_string();
                        this.apply_wfc_field(field, &text, cx);
                    }
                }),
            );
            inputs.insert(field, input);
        }
        let piece_select = create_searchable_select(Vec::new(), None, window, cx);
        subscriptions.push(cx.subscribe_in(
            &piece_select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, _, cx| {
                if let SelectEvent::Confirm(Some(value)) = event {
                    let structure = (!value.is_empty()).then(|| value.clone());
                    this.edit_selected_wfc_piece(cx, |piece| piece.structure = structure);
                }
            },
        ));
        Self {
            selected_piece: 0,
            status: WfcStatus::Idle,
            piece_select,
            mesh_revision: 0,
            inputs,
            request_generation: 0,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn input(&self, field: WfcField) -> &Entity<InputState> {
        &self.inputs[&field]
    }
}

impl WfcField {
    fn all() -> Vec<Self> {
        let mut fields = vec![
            Self::Attempts,
            Self::Passages,
            Self::Oriented,
            Self::PieceWeight,
            Self::PieceMinimum,
            Self::PieceMaximum,
            Self::PieceLayers,
            Self::PieceFilter,
            Self::Seed,
        ];
        for axis in 0..3 {
            fields.extend([Self::PieceSize(axis), Self::Grid(axis), Self::Anchor(axis)]);
        }
        for face in 0..6 {
            fields.extend([Self::Border(face), Self::PieceFace(face)]);
        }
        fields
    }

    fn placeholder(self) -> &'static str {
        match self {
            Self::Border(_) => "Livre",
            Self::Passages | Self::Oriented => "rótulo, rótulo…",
            Self::PieceMaximum => "Sem limite",
            Self::PieceLayers => "Todos",
            Self::PieceFace(_) => "Rótulo",
            Self::PieceFilter => "Filtrar…",
            _ => "",
        }
    }

    fn is_piece_field(self) -> bool {
        matches!(
            self,
            Self::PieceWeight
                | Self::PieceMinimum
                | Self::PieceMaximum
                | Self::PieceLayers
                | Self::PieceFace(_)
        )
    }

    fn text(self, area: &WfcStructureAsset, piece: Option<&WfcPiece>) -> String {
        let rules = &area.rules;
        match self {
            Self::PieceSize(axis) => rules.piece_size[axis].to_string(),
            Self::Grid(axis) => rules.grid[axis].to_string(),
            Self::Anchor(axis) => area.anchor_offset[axis].to_string(),
            Self::Attempts => rules.max_attempts.to_string(),
            Self::Border(face) => rules.border.as_array()[face].join(", "),
            Self::Passages => rules.passages.join(", "),
            Self::Oriented => rules.oriented.join(", "),
            Self::PieceFilter | Self::Seed => String::new(),
            Self::PieceWeight
            | Self::PieceMinimum
            | Self::PieceMaximum
            | Self::PieceLayers
            | Self::PieceFace(_) => piece.map_or_else(String::new, |piece| match self {
                Self::PieceWeight => piece.weight.to_string(),
                Self::PieceMinimum => piece.min_count.to_string(),
                Self::PieceMaximum => piece
                    .max_count
                    .map_or_else(String::new, |maximum| maximum.to_string()),
                Self::PieceLayers => format_layer_range(piece.layers),
                Self::PieceFace(face) => piece.faces.as_array()[face].clone(),
                _ => String::new(),
            }),
        }
    }

    fn apply_to_area(self, area: &mut WfcStructureAsset, text: &str) {
        let text = text.trim();
        let rules = &mut area.rules;
        match self {
            Self::PieceSize(axis) => assign_parsed(&mut rules.piece_size[axis], text),
            Self::Grid(axis) => assign_parsed(&mut rules.grid[axis], text),
            Self::Anchor(axis) => assign_parsed(&mut area.anchor_offset[axis], text),
            Self::Attempts => assign_parsed(&mut rules.max_attempts, text),
            Self::Border(face) => *rules.border.as_array_mut()[face] = parse_label_list(text),
            Self::Passages => rules.passages = parse_label_list(text),
            Self::Oriented => rules.oriented = parse_label_list(text),
            _ => {}
        }
    }

    fn apply_to_piece(self, piece: &mut WfcPiece, text: &str) {
        let text = text.trim();
        match self {
            Self::PieceWeight => assign_parsed(&mut piece.weight, text),
            Self::PieceMinimum => assign_parsed(&mut piece.min_count, text),
            Self::PieceMaximum if text.is_empty() => piece.max_count = None,
            Self::PieceMaximum => {
                if let Ok(maximum) = text.parse() {
                    piece.max_count = Some(maximum);
                }
            }
            Self::PieceLayers => {
                if let Some(layers) = parse_layer_range(text) {
                    piece.layers = layers;
                }
            }
            Self::PieceFace(face) => *piece.faces.as_array_mut()[face] = text.to_string(),
            _ => {}
        }
    }
}

impl VoxModStudioApp {
    pub(crate) fn structure_kind_at(&self, index: usize) -> SelectedStructureKind {
        let static_count = self.project.static_structures.len();
        let procedural_count = self.project.procedural_structures.len();
        if index < static_count {
            SelectedStructureKind::Static(index)
        } else if index < static_count + procedural_count {
            SelectedStructureKind::Procedural(index - static_count)
        } else {
            SelectedStructureKind::Wfc(index - static_count - procedural_count)
        }
    }

    pub(crate) fn selected_structure_list_index(&self) -> usize {
        let static_count = self.project.static_structures.len();
        match self.selected_structure {
            SelectedStructureKind::Static(index) => index,
            SelectedStructureKind::Procedural(index) => static_count + index,
            SelectedStructureKind::Wfc(index) => {
                static_count + self.project.procedural_structures.len() + index
            }
        }
    }

    pub(crate) fn select_structure_at(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.structure_kind_at(index) {
            SelectedStructureKind::Static(static_index) => {
                self.select_static_structure(static_index, window, cx);
            }
            SelectedStructureKind::Procedural(procedural_index) => {
                self.select_procedural_structure(procedural_index, window, cx);
            }
            SelectedStructureKind::Wfc(area_index) => {
                self.select_wfc_structure(area_index, window, cx);
            }
        }
        self.sync_active_tab_attachments(window, cx);
    }

    pub(crate) fn select_wfc_structure(
        &mut self,
        area_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gameplay_mode {
            self.disable_gameplay_mode(cx);
        }
        self.sim_pause_ticks(cx);
        self.sim_tick_count = 0;
        self.selected_structure = SelectedStructureKind::Wfc(area_index);
        self.wfc_editor.selected_piece = 0;
        self.sim_canvas = None;
        self.active_slice_y = None;
        self.hover_hit = None;
        self.box_start = None;
        if let Some(area) = self.selected_wfc_structure() {
            self.structure_camera = OrbitCamera::for_structure(area.empty_canvas().size);
        }
        self.sync_inputs(window, cx);
        self.refresh_wfc_preview(cx);
        cx.notify();
    }

    pub(crate) fn selected_wfc_structure(&self) -> Option<&WfcStructureAsset> {
        let SelectedStructureKind::Wfc(area_index) = self.selected_structure else {
            return None;
        };
        self.project.wfc_structures.get(area_index)
    }

    pub(crate) fn sync_wfc_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = self.selected_wfc_structure().cloned() else {
            return;
        };
        let piece_index = self
            .wfc_editor
            .selected_piece
            .min(area.rules.pieces.len().saturating_sub(1));
        self.wfc_editor.selected_piece = piece_index;
        let piece = area.rules.pieces.get(piece_index);
        for (&field, input) in &self.wfc_editor.inputs {
            let text = match field {
                WfcField::PieceFilter => continue,
                WfcField::Seed => self.sim_seed.to_string(),
                _ => field.text(&area, piece),
            };
            input.update(cx, |state, cx| state.set_value(text, window, cx));
        }

        let mod_id = &self.project.manifest.id;
        let selected_reference = piece
            .and_then(|piece| piece.structure.as_deref())
            .unwrap_or_default();
        let selected_name = strip_mod_prefix(selected_reference, mod_id).to_string();
        let mut options = vec![SearchableOption::new("", FREE_SPACE_LABEL)];
        options.extend(self.project.static_structures.iter().map(|structure| {
            let [width, height, depth] = structure.size;
            SearchableOption::new(
                structure.name.clone(),
                format!("{} ({width}×{height}×{depth})", structure.name),
            )
        }));
        if !options.iter().any(|option| option.value == selected_name) {
            options.push(SearchableOption::new(
                selected_name.clone(),
                selected_name.clone(),
            ));
        }
        sync_searchable_select(
            &self.wfc_editor.piece_select,
            Some(options),
            Some(&selected_name),
            window,
            cx,
        );
    }

    pub(crate) fn edit_selected_wfc_structure(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut WfcStructureAsset),
    ) {
        let SelectedStructureKind::Wfc(area_index) = self.selected_structure else {
            return;
        };
        let Some(area) = self.project.wfc_structures.get_mut(area_index) else {
            return;
        };
        let previous = area.clone();
        edit(area);
        if *area == previous {
            return;
        }
        self.mark_project_dirty();
        self.refresh_wfc_preview(cx);
        cx.notify();
    }

    pub(crate) fn edit_selected_wfc_piece(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut WfcPiece),
    ) {
        let piece_index = self.wfc_editor.selected_piece;
        self.edit_selected_wfc_structure(cx, |area| {
            if let Some(piece) = area.rules.pieces.get_mut(piece_index) {
                edit(piece);
            }
        });
    }

    pub(crate) fn select_wfc_piece(
        &mut self,
        piece_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.wfc_editor.selected_piece = piece_index;
        self.sync_wfc_inputs(window, cx);
        cx.notify();
    }

    pub(crate) fn add_wfc_piece(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = self.selected_wfc_structure() else {
            return;
        };
        let mod_id = self.project.manifest.id.clone();
        let structure = self
            .project
            .static_structures
            .iter()
            .filter(|structure| structure.size == area.rules.piece_size)
            .map(|structure| structure.name.clone())
            .find(|name| {
                !area.rules.pieces.iter().any(|piece| {
                    piece
                        .structure
                        .as_deref()
                        .map(|reference| strip_mod_prefix(reference, &mod_id))
                        == Some(name.as_str())
                })
            });
        let new_index = area.rules.pieces.len();
        self.edit_selected_wfc_structure(cx, |area| {
            let faces = area
                .rules
                .pieces
                .last()
                .map_or_else(WfcFaces::default, |piece| piece.faces.clone());
            area.rules.pieces.push(WfcPiece {
                structure,
                weight: 1,
                allow_rotation: area.rules.piece_size[0] == area.rules.piece_size[2],
                min_count: 0,
                max_count: None,
                layers: None,
                terrain: WfcTerrain::Free,
                faces,
            });
        });
        self.select_wfc_piece(new_index, window, cx);
    }

    pub(crate) fn duplicate_wfc_piece(
        &mut self,
        piece_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_selected_wfc_structure(cx, |area| {
            if let Some(piece) = area.rules.pieces.get(piece_index).cloned() {
                area.rules.pieces.insert(piece_index + 1, piece);
            }
        });
        self.select_wfc_piece(piece_index + 1, window, cx);
    }

    pub(crate) fn delete_wfc_piece(
        &mut self,
        piece_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_selected_wfc_structure(cx, |area| {
            if piece_index < area.rules.pieces.len() {
                area.rules.pieces.remove(piece_index);
            }
        });
        let selected_piece = self.wfc_editor.selected_piece;
        let next_piece = if piece_index < selected_piece {
            selected_piece - 1
        } else {
            selected_piece
        };
        self.select_wfc_piece(next_piece, window, cx);
    }

    pub(crate) fn add_wfc_area_from_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (area, structures) = build_wfc_area_preset(&self.project);
        let message = format!(
            "Área '{}' criada com {} peças de exemplo",
            area.name,
            structures.len()
        );
        self.project.static_structures.extend(structures);
        self.project.wfc_structures.push(area);
        self.mark_project_dirty();
        self.thumbnails_dirty = true;
        self.select_wfc_structure(self.project.wfc_structures.len() - 1, window, cx);
        self.status_message = message;
        cx.notify();
    }

    pub(crate) fn set_wfc_seed(&mut self, seed: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.sim_seed = seed;
        self.wfc_editor
            .input(WfcField::Seed)
            .clone()
            .update(cx, |state, cx| {
                state.set_value(seed.to_string(), window, cx)
            });
        self.refresh_wfc_preview(cx);
        cx.notify();
    }

    pub(crate) fn refresh_wfc_preview(&mut self, cx: &mut Context<Self>) {
        let Some(area) = self.selected_wfc_structure() else {
            return;
        };
        let empty_canvas = area.empty_canvas();
        let source = WfcPreviewSource::collect(&self.project, area);
        let request = self.begin_wfc_request("Gerando…");
        let source = match source {
            Ok(source) => source,
            Err(message) => {
                self.show_wfc_canvas(empty_canvas);
                self.fail_wfc_request(message);
                return;
            }
        };
        let seed = self.sim_seed;
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background.spawn(async move { source.generate(seed) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.wfc_editor.request_generation == request {
                    this.finish_wfc_preview(seed, result, empty_canvas);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn test_wfc_seeds(&mut self, cx: &mut Context<Self>) {
        let Some(area) = self.selected_wfc_structure() else {
            return;
        };
        let source = match WfcPreviewSource::collect(&self.project, area) {
            Ok(source) => source,
            Err(message) => {
                self.fail_wfc_request(message);
                cx.notify();
                return;
            }
        };
        let request = self.begin_wfc_request(&format!("Testando {SEED_TEST_COUNT} seeds…"));
        let first_seed = self.sim_seed;
        let background = cx.background_executor().clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { source.test_seeds(first_seed, SEED_TEST_COUNT) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.wfc_editor.request_generation == request {
                    this.finish_wfc_seed_test(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn can_save_wfc_result(&self) -> bool {
        self.sim_canvas.as_ref().is_some_and(|canvas| {
            canvas.size[0] <= MAX_STRUCTURE_EXTENT_XZ
                && canvas.size[1] <= MAX_STRUCTURE_EXTENT_Y
                && canvas.size[2] <= MAX_STRUCTURE_EXTENT_XZ
                && canvas.voxels.iter().any(Option::is_some)
        })
    }

    pub(crate) fn save_wfc_result_as_static(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_save_wfc_result() {
            return;
        }
        let Some(mut structure) = self.sim_canvas.clone() else {
            return;
        };
        let existing_names = self.project.all_structure_names();
        structure.name = next_unique_name(&format!("{}_resultado", structure.name), |candidate| {
            existing_names.iter().any(|existing| existing == candidate)
        });
        let name = structure.name.clone();
        self.project.static_structures.push(structure);
        self.mark_project_dirty();
        self.thumbnails_dirty = true;
        self.select_static_structure(self.project.static_structures.len() - 1, window, cx);
        self.status_message = format!("Resultado salvo como estrutura estática '{name}'");
        cx.notify();
    }

    fn apply_wfc_field(&mut self, field: WfcField, text: &str, cx: &mut Context<Self>) {
        match field {
            WfcField::PieceFilter => cx.notify(),
            WfcField::Seed => {
                if let Ok(seed) = text.trim().parse::<u32>()
                    && seed != self.sim_seed
                {
                    self.sim_seed = seed;
                    self.refresh_wfc_preview(cx);
                    cx.notify();
                }
            }
            _ if field.is_piece_field() => {
                self.edit_selected_wfc_piece(cx, |piece| field.apply_to_piece(piece, text));
            }
            _ => self.edit_selected_wfc_structure(cx, |area| field.apply_to_area(area, text)),
        }
    }

    fn begin_wfc_request(&mut self, message: &str) -> u64 {
        self.wfc_editor.request_generation += 1;
        self.wfc_editor.status = WfcStatus::Working(message.to_string());
        self.wfc_editor.request_generation
    }

    fn fail_wfc_request(&mut self, message: String) {
        self.push_sim_log(format!("WFC: {message}"));
        self.wfc_editor.status = WfcStatus::Failed(capitalize(&message));
    }

    fn finish_wfc_preview(
        &mut self,
        seed: u32,
        result: Result<WfcPreview, String>,
        empty_canvas: StaticStructureAsset,
    ) {
        match result {
            Ok(preview) => {
                self.wfc_editor.status = WfcStatus::Ready(format!(
                    "{} peças · tentativa {}",
                    preview.placed_pieces, preview.attempts
                ));
                self.show_wfc_canvas(preview.canvas);
            }
            Err(message) => {
                let warnings = self
                    .selected_wfc_structure()
                    .map(|area| connection_warnings(&area.rules))
                    .unwrap_or_default();
                for warning in warnings {
                    self.push_sim_log(format!("WFC: {warning}"));
                }
                self.fail_wfc_request(format!("Seed {seed}: {message}"));
                self.show_wfc_canvas(empty_canvas);
            }
        }
    }

    fn finish_wfc_seed_test(&mut self, result: Result<WfcSeedReport, String>) {
        let report = match result {
            Ok(report) => report,
            Err(message) => return self.fail_wfc_request(message),
        };
        for (seed, message) in &report.failures {
            self.push_sim_log(format!("WFC: seed {seed}: {message}"));
        }
        let summary = format!(
            "{} de {} seeds geraram a área",
            report.tested as usize - report.failures.len(),
            report.tested
        );
        if report.failures.is_empty() {
            self.wfc_editor.status = WfcStatus::Ready(summary);
        } else {
            self.fail_wfc_request(summary);
        }
    }

    fn show_wfc_canvas(&mut self, canvas: StaticStructureAsset) {
        self.sim_canvas = Some(canvas);
        self.wfc_editor.mesh_revision += 1;
        self.structure_preview_dirty = true;
    }
}

fn capitalize(message: &str) -> String {
    let mut characters = message.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(characters).collect()
    })
}

fn assign_parsed<Number: std::str::FromStr>(target: &mut Number, text: &str) {
    if let Ok(value) = text.parse() {
        *target = value;
    }
}
