use std::collections::{HashMap, HashSet};

use taffy::prelude::*;
use winit::event::WindowEvent;

use crate::atlas::UiTextureAtlas;
use crate::data_store::{UiDataStore, UiRow};
use crate::expr::{CompiledExpr, CompiledTemplate};
use crate::input::{HitTarget, HitTargetKind, UiInputState};
use crate::painter::{
    apply_opacity, emit_nine_slice, intersect_clip, make_border_rect, make_gradient_rect,
    make_icon_tinted_rect, make_shadow_rect, make_text_glyph_rect, make_ui_atlas_rect,
};
use crate::patch::{UiSchemaError, compose_ui_bundle};
use crate::schema::{
    FillDirection, TextAlign, UiAction, UiBundle, UiLayer, UiNodeDef, UiNodeKind, UiScreenDef,
};
use crate::style::{
    FlexAlign, FlexJustify, GradientDirection, OverflowMode, PositionMode, ThemeRegistry,
    UiStyleDef,
};
use crate::text::UiTextEngine;
use crate::translator::make_solid_rect;
use crate::types::{AtlasUploadRegion, UiElement};

const DEFAULT_FONT_SIZE: f32 = 14.0;
const DEFAULT_TEXT_COLOR: u32 = 0xFFFF_FFFF;

struct CompiledNode {
    key: String,
    def: UiNodeDef,
    visible_expr: Option<CompiledExpr>,
    enabled_expr: Option<CompiledExpr>,
    text_template: Option<CompiledTemplate>,
    progress_value_expr: Option<CompiledExpr>,
    progress_min_expr: Option<CompiledExpr>,
    progress_max_expr: Option<CompiledExpr>,
    list_template: Option<Box<CompiledNode>>,
    children: Vec<CompiledNode>,
}

struct CompiledScreen {
    def: UiScreenDef,
    root: CompiledNode,
    open: bool,
    context_entity: u64,
    data_paths: HashSet<String>,
}

pub struct UiRuntime {
    theme: ThemeRegistry,
    screens: Vec<CompiledScreen>,
    warnings: Vec<String>,
    data_store: UiDataStore,
    active_data_paths: HashSet<String>,
    texture_atlas: UiTextureAtlas,
    text_engine: UiTextEngine,
    input: UiInputState,
    hit_targets: Vec<HitTarget>,
    node_rects: HashMap<String, [f32; 4]>,
    elements_hud: Vec<UiElement>,
    elements_overlay: Vec<UiElement>,
    progress_cache: HashMap<String, f32>,
    last_scale_factor: f32,
}

impl UiRuntime {
    pub fn new(ui_atlas_size: u32, text_atlas_size: u32) -> Self {
        Self {
            theme: ThemeRegistry::new(),
            screens: Vec::new(),
            warnings: Vec::new(),
            data_store: UiDataStore::new(),
            active_data_paths: HashSet::new(),
            texture_atlas: UiTextureAtlas::new(ui_atlas_size, ui_atlas_size),
            text_engine: UiTextEngine::new(text_atlas_size, text_atlas_size),
            input: UiInputState::default(),
            hit_targets: Vec::new(),
            node_rects: HashMap::new(),
            elements_hud: Vec::new(),
            elements_overlay: Vec::new(),
            progress_cache: HashMap::new(),
            last_scale_factor: 1.0,
        }
    }

    pub fn load_bundle(&mut self, bundle: &UiBundle) -> Result<Vec<String>, UiSchemaError> {
        let composed = compose_ui_bundle(bundle)?;
        self.theme = composed.theme;
        self.warnings = composed.warnings.clone();
        self.texture_atlas.clear();

        for (name, png_bytes) in &bundle.textures {
            let _ = self.texture_atlas.insert_png(name.clone(), png_bytes);
        }
        for (_, font_bytes) in &bundle.fonts {
            self.text_engine.load_font_bytes(font_bytes.clone());
        }

        let mut compiled_screens = Vec::with_capacity(composed.screens.len());
        for screen_def in composed.screens {
            let mut data_paths = HashSet::new();
            let root = compile_node(&screen_def.id, &screen_def.root, 0, &mut data_paths)?;
            compiled_screens.push(CompiledScreen {
                open: screen_def.default_open,
                def: screen_def,
                root,
                context_entity: 0,
                data_paths,
            });
        }
        compiled_screens.sort_by_key(|screen| (screen.def.layer, screen.def.z_index));
        self.screens = compiled_screens;
        self.rebuild_active_data_paths();
        Ok(composed.warnings)
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn data_store(&self) -> &UiDataStore {
        &self.data_store
    }

    pub fn data_store_mut(&mut self) -> &mut UiDataStore {
        &mut self.data_store
    }

    pub fn active_data_paths(&self) -> &HashSet<String> {
        &self.active_data_paths
    }

    pub fn context_entities(&self) -> HashMap<String, u64> {
        let mut map = HashMap::new();
        for screen in &self.screens {
            if screen.context_entity != 0 {
                map.insert(screen.def.id.clone(), screen.context_entity);
            }
        }
        map
    }

    pub fn set_screen_open(&mut self, screen_id: &str, open: bool) {
        if let Some(screen) = self
            .screens
            .iter_mut()
            .find(|item| item.def.id == screen_id)
        {
            if screen.open != open {
                screen.open = open;
                self.rebuild_active_data_paths();
            }
        }
    }

    pub fn is_screen_open(&self, screen_id: &str) -> bool {
        self.screens
            .iter()
            .any(|item| item.def.id == screen_id && item.open)
    }

    pub fn set_screen_context_entity(&mut self, screen_id: &str, entity_bits: Option<u64>) {
        if let Some(screen) = self
            .screens
            .iter_mut()
            .find(|item| item.def.id == screen_id)
        {
            screen.context_entity = entity_bits.unwrap_or(0);
        }
    }

    pub fn blocks_gameplay_input(&self) -> bool {
        self.screens
            .iter()
            .any(|screen| screen.open && screen.def.blocks_input)
    }

    pub fn on_window_event(&mut self, event: &WindowEvent, scale_factor: f32) -> bool {
        self.last_scale_factor = scale_factor.max(0.5);
        self.input
            .process_window_event(event, self.last_scale_factor, &self.hit_targets)
    }

    pub fn take_actions(&mut self) -> Vec<UiAction> {
        let actions = self.input.take_actions();
        let mut external_actions = Vec::with_capacity(actions.len());
        for action in actions {
            match action {
                UiAction::OpenScreen { screen } => self.set_screen_open(&screen, true),
                UiAction::CloseScreen { screen } => self.set_screen_open(&screen, false),
                UiAction::ToggleScreen { screen } => {
                    let next = !self.is_screen_open(&screen);
                    self.set_screen_open(&screen, next);
                }
                UiAction::SetState { key, value } => {
                    if let Some(existing) = self.data_store.get(&key).cloned()
                        && value.is_null()
                    {
                        self.data_store
                            .set(key, crate::data_store::UiValue::Bool(!existing.as_bool()));
                    } else if let Some(b) = value.as_bool() {
                        self.data_store
                            .set(key, crate::data_store::UiValue::Bool(b));
                    } else if let Some(i) = value.as_i64() {
                        self.data_store.set(key, crate::data_store::UiValue::Int(i));
                    } else if let Some(f) = value.as_f64() {
                        self.data_store
                            .set(key, crate::data_store::UiValue::Float(f));
                    } else if let Some(s) = value.as_str() {
                        self.data_store
                            .set(key, crate::data_store::UiValue::Text(s.to_owned()));
                    }
                }
                other => external_actions.push(other),
            }
        }
        external_actions
    }

    pub fn update(&mut self, viewport_physical: [u32; 2], scale_factor: f32, delta_seconds: f32) {
        let _zone = vox_tracy::zone_span("ui_runtime_update");
        self.last_scale_factor = scale_factor.max(0.5);
        let logical_width = (viewport_physical[0] as f32) / self.last_scale_factor;
        let logical_height = (viewport_physical[1] as f32) / self.last_scale_factor;
        let full_clip = [
            0.0,
            0.0,
            viewport_physical[0] as f32,
            viewport_physical[1] as f32,
        ];

        self.elements_hud.clear();
        self.elements_overlay.clear();
        self.hit_targets.clear();
        self.node_rects.clear();

        let screen_count = self.screens.len();
        for screen_index in 0..screen_count {
            if !self.screens[screen_index].open {
                continue;
            }
            let layer = self.screens[screen_index].def.layer;
            let screen_id = self.screens[screen_index].def.id.clone();
            let context_entity = self.screens[screen_index].context_entity;
            let mut taffy: TaffyTree<Option<String>> = TaffyTree::new();
            let mut layout_entries = Vec::new();

            let root_id = {
                let _layout_zone = vox_tracy::zone_span("ui_runtime_layout");
                let root_node = &self.screens[screen_index].root;
                let root_taffy = build_taffy_tree(
                    &mut taffy,
                    &self.theme,
                    &self.data_store,
                    &mut self.text_engine,
                    root_node,
                    &self.input,
                    None,
                    &mut layout_entries,
                );
                if let Some(root_taffy) = root_taffy {
                    let available = Size {
                        width: AvailableSpace::Definite(logical_width),
                        height: AvailableSpace::Definite(logical_height),
                    };
                    let _ = taffy.compute_layout(root_taffy, available);
                    Some(root_taffy)
                } else {
                    None
                }
            };

            let Some(_root_taffy) = root_id else {
                continue;
            };

            let _paint_zone = vox_tracy::zone_span("ui_runtime_paint");
            let out_elements = if layer == UiLayer::Hud {
                &mut self.elements_hud
            } else {
                &mut self.elements_overlay
            };
            paint_layout_tree(
                &taffy,
                &self.theme,
                &self.data_store,
                &self.texture_atlas,
                &mut self.text_engine,
                &self.input,
                &mut self.progress_cache,
                &mut self.hit_targets,
                &mut self.node_rects,
                out_elements,
                &screen_id,
                context_entity,
                &layout_entries,
                self.last_scale_factor,
                delta_seconds,
                full_clip,
            );
        }
    }

    pub fn hud_elements(&self) -> &[UiElement] {
        &self.elements_hud
    }

    pub fn overlay_elements(&self) -> &[UiElement] {
        &self.elements_overlay
    }

    pub fn node_rect_by_id(&self, node_id: &str) -> Option<[f32; 4]> {
        self.node_rects.get(node_id).copied()
    }

    pub fn node_id_at_point(&self, logical_point: [f32; 2], id_prefix: &str) -> Option<String> {
        let mut best: Option<&String> = None;
        for (id, rect) in &self.node_rects {
            if !id.starts_with(id_prefix) {
                continue;
            }
            if logical_point[0] >= rect[0]
                && logical_point[1] >= rect[1]
                && logical_point[0] < rect[2]
                && logical_point[1] < rect[3]
            {
                best = Some(id);
            }
        }
        best.cloned()
    }

    pub fn take_pending_uploads(&mut self) -> Vec<AtlasUploadRegion> {
        let mut uploads = self.texture_atlas.take_pending_uploads();
        uploads.extend(self.text_engine.take_pending_uploads());
        uploads
    }

    fn rebuild_active_data_paths(&mut self) {
        self.active_data_paths.clear();
        for screen in &self.screens {
            if screen.open {
                self.active_data_paths.extend(screen.data_paths.iter().cloned());
            }
        }
    }
}

struct LayoutEntry<'a> {
    node_id: NodeId,
    compiled: &'a CompiledNode,
    style: UiStyleDef,
    enabled: bool,
    children: Vec<LayoutEntry<'a>>,
    measured_text: Option<String>,
    item_scope_row: Option<(&'a str, &'a UiRow)>,
}

fn compile_node(
    screen_id: &str,
    def: &UiNodeDef,
    index: usize,
    data_paths: &mut HashSet<String>,
) -> Result<CompiledNode, UiSchemaError> {
    let key = def
        .id
        .clone()
        .unwrap_or_else(|| format!("{screen_id}/node_{index}"));
    let visible_expr = match &def.visible_when {
        Some(raw) => {
            let expr = CompiledExpr::parse(raw).map_err(|err| UiSchemaError::InvalidExpression {
                context: format!("{key}.visible_when"),
                message: err.to_string(),
            })?;
            expr.collect_paths(data_paths);
            Some(expr)
        }
        None => None,
    };
    let enabled_expr = match &def.enabled_when {
        Some(raw) => {
            let expr = CompiledExpr::parse(raw).map_err(|err| UiSchemaError::InvalidExpression {
                context: format!("{key}.enabled_when"),
                message: err.to_string(),
            })?;
            expr.collect_paths(data_paths);
            Some(expr)
        }
        None => None,
    };
    let mut text_template = None;
    let mut progress_value_expr = None;
    let mut progress_min_expr = None;
    let mut progress_max_expr = None;

    let mut list_template = None;

    match &def.kind {
        UiNodeKind::Text { text, .. } => {
            let template =
                CompiledTemplate::parse(text).map_err(|err| UiSchemaError::InvalidExpression {
                    context: format!("{key}.text"),
                    message: err.to_string(),
                })?;
            template.collect_paths(data_paths);
            text_template = Some(template);
        }
        UiNodeKind::Image {
            icon_binding: Some(binding),
            ..
        } => {
            data_paths.insert(binding.clone());
        }
        UiNodeKind::ProgressBar {
            value, min, max, ..
        } => {
            let expr =
                CompiledExpr::parse(value).map_err(|err| UiSchemaError::InvalidExpression {
                    context: format!("{key}.value"),
                    message: err.to_string(),
                })?;
            expr.collect_paths(data_paths);
            progress_value_expr = Some(expr);
            if let Some(raw_min) = min {
                let min_expr = CompiledExpr::parse(raw_min).map_err(|err| {
                    UiSchemaError::InvalidExpression {
                        context: format!("{key}.min"),
                        message: err.to_string(),
                    }
                })?;
                min_expr.collect_paths(data_paths);
                progress_min_expr = Some(min_expr);
            }
            if let Some(raw_max) = max {
                let max_expr = CompiledExpr::parse(raw_max).map_err(|err| {
                    UiSchemaError::InvalidExpression {
                        context: format!("{key}.max"),
                        message: err.to_string(),
                    }
                })?;
                max_expr.collect_paths(data_paths);
                progress_max_expr = Some(max_expr);
            }
        }
        UiNodeKind::List {
            source, template, ..
        } => {
            data_paths.insert(source.clone());
            list_template = Some(Box::new(compile_node(key.as_str(), template, 0, data_paths)?));
        }
        _ => {}
    }

    let mut children = Vec::with_capacity(def.children.len());
    for (child_index, child_def) in def.children.iter().enumerate() {
        children.push(compile_node(&key, child_def, child_index, data_paths)?);
    }

    Ok(CompiledNode {
        key,
        def: def.clone(),
        visible_expr,
        enabled_expr,
        text_template,
        progress_value_expr,
        progress_min_expr,
        progress_max_expr,
        list_template,
        children,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_taffy_tree<'a>(
    taffy: &mut TaffyTree<Option<String>>,
    theme: &ThemeRegistry,
    store: &'a UiDataStore,
    text_engine: &mut UiTextEngine,
    node: &'a CompiledNode,
    input: &UiInputState,
    item_scope: Option<(&'a str, &'a UiRow)>,
    out_entries: &mut Vec<LayoutEntry<'a>>,
) -> Option<NodeId> {
    if let Some(visible_expr) = &node.visible_expr
        && !visible_expr.eval(store, item_scope).as_bool()
    {
        return None;
    }

    let enabled = node
        .enabled_expr
        .as_ref()
        .map(|expr| expr.eval(store, item_scope).as_bool())
        .unwrap_or(true);
    let extra_style = if !enabled {
        node.def.disabled_style.as_ref()
    } else if input.pressed_node.as_deref() == Some(node.key.as_str()) {
        node.def.pressed_style.as_ref()
    } else if input.hovered_node.as_deref() == Some(node.key.as_str()) {
        node.def.hover_style.as_ref()
    } else if input.focused_node.as_deref() == Some(node.key.as_str()) {
        node.def.focused_style.as_ref()
    } else {
        None
    };

    let resolved_style = theme.resolve_style(&node.def.classes, &node.def.style, extra_style);
    let mut taffy_style = to_taffy_style(&node.def.kind, &resolved_style);

    let mut measured_text = None;
    if let UiNodeKind::Text {
        font_size, wrap, ..
    } = &node.def.kind
    {
        let text = node
            .text_template
            .as_ref()
            .map(|tpl| tpl.render(store, item_scope))
            .unwrap_or_default();
        let size_px = font_size
            .or(resolved_style.font_size)
            .unwrap_or(DEFAULT_FONT_SIZE);
        let max_w = match &node.def.style.width {
            Some(crate::style::UiLength::Px(length)) => Some(*length),
            _ => None,
        };
        let measured = text_engine.measure_text(&text, size_px, max_w, *wrap);
        if taffy_style.size.width == Dimension::auto() {
            taffy_style.size.width = Dimension::length(measured[0]);
        }
        if taffy_style.size.height == Dimension::auto() {
            taffy_style.size.height = Dimension::length(measured[1]);
        }
        measured_text = Some(text);
    }

    let mut child_entries = Vec::new();
    let mut child_ids = Vec::new();
    if let UiNodeKind::List {
        source, item_alias, ..
    } = &node.def.kind
        && let Some(template) = &node.list_template
        && let Some(rows) = store.get_list(source)
    {
        for row in rows {
            if let Some(child_id) = build_taffy_tree(
                taffy,
                theme,
                store,
                text_engine,
                template,
                input,
                Some((item_alias.as_str(), row)),
                &mut child_entries,
            ) {
                child_ids.push(child_id);
            }
        }
    } else {
        for child in &node.children {
            if let Some(child_id) = build_taffy_tree(
                taffy,
                theme,
                store,
                text_engine,
                child,
                input,
                item_scope,
                &mut child_entries,
            ) {
                child_ids.push(child_id);
            }
        }
    }

    let node_id = taffy.new_with_children(taffy_style, &child_ids).ok()?;
    out_entries.push(LayoutEntry {
        node_id,
        compiled: node,
        style: resolved_style,
        enabled,
        children: child_entries,
        measured_text,
        item_scope_row: item_scope,
    });
    Some(node_id)
}

fn to_taffy_style(kind: &UiNodeKind, style: &UiStyleDef) -> Style {
    let mut out = Style::default();
    out.display = match kind {
        UiNodeKind::Grid { .. } => Display::Grid,
        _ => Display::Flex,
    };
    out.flex_direction = match kind {
        UiNodeKind::Row => FlexDirection::Row,
        UiNodeKind::Column => FlexDirection::Column,
        _ => FlexDirection::Column,
    };
    if let UiNodeKind::Grid { columns } = kind {
        out.grid_template_columns =
            vec![GridTemplateComponent::Single(fr(1.0)); (*columns).max(1) as usize];
    }
    if matches!(kind, UiNodeKind::Spacer) {
        out.flex_grow = 1.0;
    }
    if let Some(PositionMode::Absolute) = style.position {
        out.position = Position::Absolute;
    }
    if let Some(left) = style.left {
        out.inset.left = left.to_taffy_lpa();
    }
    if let Some(right) = style.right {
        out.inset.right = right.to_taffy_lpa();
    }
    if let Some(top) = style.top {
        out.inset.top = top.to_taffy_lpa();
    }
    if let Some(bottom) = style.bottom {
        out.inset.bottom = bottom.to_taffy_lpa();
    }
    if let Some(width) = style.width {
        out.size.width = width.to_taffy_dimension();
    }
    if let Some(height) = style.height {
        out.size.height = height.to_taffy_dimension();
    }
    if let Some(min_width) = style.min_width {
        out.min_size.width = min_width.to_taffy_lpa();
    }
    if let Some(min_height) = style.min_height {
        out.min_size.height = min_height.to_taffy_lpa();
    }
    if let Some(max_width) = style.max_width {
        out.max_size.width = max_width.to_taffy_lpa();
    }
    if let Some(max_height) = style.max_height {
        out.max_size.height = max_height.to_taffy_lpa();
    }
    if let Some(padding) = style.padding {
        let [top, right, bottom, left] = padding.as_trbl();
        out.padding = Rect {
            top: LengthPercentage::length(top),
            right: LengthPercentage::length(right),
            bottom: LengthPercentage::length(bottom),
            left: LengthPercentage::length(left),
        };
    }
    if let Some(margin) = style.margin {
        let [top, right, bottom, left] = margin.as_trbl();
        out.margin = Rect {
            top: LengthPercentageAuto::length(top),
            right: LengthPercentageAuto::length(right),
            bottom: LengthPercentageAuto::length(bottom),
            left: LengthPercentageAuto::length(left),
        };
    }
    if let Some(gap) = style.gap {
        out.gap = Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(gap),
        };
    }
    if let Some(grow) = style.flex_grow {
        out.flex_grow = grow;
    }
    if let Some(shrink) = style.flex_shrink {
        out.flex_shrink = shrink;
    }
    if let Some(align) = style.align_items {
        out.align_items = match align {
            FlexAlign::Start => AlignItems::START,
            FlexAlign::Center => AlignItems::CENTER,
            FlexAlign::End => AlignItems::END,
            FlexAlign::Stretch => AlignItems::STRETCH,
        };
    }
    if let Some(justify) = style.justify_content {
        out.justify_content = match justify {
            FlexJustify::Start => JustifyContent::START,
            FlexJustify::Center => JustifyContent::CENTER,
            FlexJustify::End => JustifyContent::END,
            FlexJustify::SpaceBetween => JustifyContent::SPACE_BETWEEN,
            FlexJustify::SpaceAround => JustifyContent::SPACE_AROUND,
            FlexJustify::SpaceEvenly => JustifyContent::SPACE_EVENLY,
        };
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn paint_layout_tree(
    taffy: &TaffyTree<Option<String>>,
    theme: &ThemeRegistry,
    store: &UiDataStore,
    texture_atlas: &UiTextureAtlas,
    text_engine: &mut UiTextEngine,
    input: &UiInputState,
    progress_cache: &mut HashMap<String, f32>,
    hit_targets: &mut Vec<HitTarget>,
    node_rects: &mut HashMap<String, [f32; 4]>,
    out: &mut Vec<UiElement>,
    screen_id: &str,
    context_entity: u64,
    entries: &[LayoutEntry<'_>],
    scale_factor: f32,
    delta_seconds: f32,
    parent_clip: [f32; 4],
) {
    for entry in entries {
        paint_entry(
            taffy,
            theme,
            store,
            texture_atlas,
            text_engine,
            input,
            progress_cache,
            hit_targets,
            node_rects,
            out,
            screen_id,
            context_entity,
            entry,
            [0.0, 0.0],
            1.0,
            scale_factor,
            delta_seconds,
            parent_clip,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_entry(
    taffy: &TaffyTree<Option<String>>,
    theme: &ThemeRegistry,
    store: &UiDataStore,
    texture_atlas: &UiTextureAtlas,
    text_engine: &mut UiTextEngine,
    input: &UiInputState,
    progress_cache: &mut HashMap<String, f32>,
    hit_targets: &mut Vec<HitTarget>,
    node_rects: &mut HashMap<String, [f32; 4]>,
    out: &mut Vec<UiElement>,
    screen_id: &str,
    context_entity: u64,
    entry: &LayoutEntry<'_>,
    parent_origin: [f32; 2],
    parent_opacity: f32,
    scale_factor: f32,
    delta_seconds: f32,
    parent_clip: [f32; 4],
) {
    let Ok(layout) = taffy.layout(entry.node_id) else {
        return;
    };
    let origin = [
        parent_origin[0] + layout.location.x,
        parent_origin[1] + layout.location.y,
    ];
    let size = [layout.size.width, layout.size.height];
    let logical_rect = [origin[0], origin[1], origin[0] + size[0], origin[1] + size[1]];
    if let Some(node_id) = &entry.compiled.def.id {
        node_rects.insert(node_id.clone(), logical_rect);
    }
    let physical_rect = [
        origin[0] * scale_factor,
        origin[1] * scale_factor,
        size[0] * scale_factor,
        size[1] * scale_factor,
    ];
    let opacity = parent_opacity * entry.style.opacity.unwrap_or(1.0);
    let radius = entry.style.corner_radius.unwrap_or(0.0) * scale_factor;

    let clip_rect = if matches!(
        entry.style.overflow,
        Some(OverflowMode::Clip | OverflowMode::Scroll)
    ) {
        intersect_clip(
            parent_clip,
            [
                physical_rect[0],
                physical_rect[1],
                physical_rect[0] + physical_rect[2],
                physical_rect[1] + physical_rect[3],
            ],
        )
    } else {
        parent_clip
    };

    if let (Some(shadow_color_raw), Some(shadow_blur)) = (
        entry.style.shadow_color.as_deref(),
        entry.style.shadow_blur,
    ) && let Some(shadow_color) = theme.resolve_color(shadow_color_raw)
    {
        let offset = entry.style.shadow_offset.unwrap_or([0.0, 2.0]);
        out.push(make_shadow_rect(
            physical_rect,
            apply_opacity(shadow_color, opacity),
            radius,
            shadow_blur * scale_factor,
            [offset[0] * scale_factor, offset[1] * scale_factor],
            clip_rect,
        ));
    }

    if let Some(gradient) = &entry.style.gradient {
        if let (Some(start), Some(end)) = (
            theme.resolve_color(&gradient.start),
            theme.resolve_color(&gradient.end),
        ) {
            out.push(make_gradient_rect(
                physical_rect,
                apply_opacity(start, opacity),
                apply_opacity(end, opacity),
                gradient.direction == GradientDirection::Horizontal,
                radius,
                clip_rect,
            ));
        }
    } else if let Some(bg_raw) = entry.style.background.as_deref()
        && let Some(bg_color) = theme.resolve_color(bg_raw)
    {
        out.push(make_solid_rect(
            physical_rect[0],
            physical_rect[1],
            physical_rect[2],
            physical_rect[3],
            apply_opacity(bg_color, opacity),
            radius,
            clip_rect,
        ));
    }

    match &entry.compiled.def.kind {
        UiNodeKind::Image {
            texture,
            icon_binding,
            nine_slice,
            tint,
        } => {
            let tint_color = tint
                .as_deref()
                .and_then(|raw| theme.resolve_color(raw))
                .unwrap_or(0xFFFF_FFFF);
            let final_tint = apply_opacity(tint_color, opacity);
            if let Some(binding) = icon_binding
                && let Some(value) = store.resolve(binding, entry.item_scope_row)
                && let Some(layer) = value.as_icon_layer()
            {
                out.push(make_icon_tinted_rect(
                    physical_rect,
                    layer,
                    final_tint,
                    clip_rect,
                ));
            } else if let Some(texture_name) = texture
                && let Some(tex) = texture_atlas.get(texture_name)
            {
                if let Some(insets) = nine_slice {
                    emit_nine_slice(
                        out,
                        physical_rect,
                        tex.uv_rect,
                        [tex.width as f32, tex.height as f32],
                        [
                            insets[0] * scale_factor,
                            insets[1] * scale_factor,
                            insets[2] * scale_factor,
                            insets[3] * scale_factor,
                        ],
                        final_tint,
                        clip_rect,
                    );
                } else {
                    out.push(make_ui_atlas_rect(
                        physical_rect,
                        tex.uv_rect,
                        final_tint,
                        radius,
                        clip_rect,
                    ));
                }
            }
        }
        UiNodeKind::ProgressBar {
            fill_color,
            fill_gradient,
            direction,
            ..
        } => {
            let min_value = entry
                .compiled
                .progress_min_expr
                .as_ref()
                .map(|expr| expr.eval(store, entry.item_scope_row).as_f64())
                .unwrap_or(0.0);
            let max_value = entry
                .compiled
                .progress_max_expr
                .as_ref()
                .map(|expr| expr.eval(store, entry.item_scope_row).as_f64())
                .unwrap_or(1.0);
            let current_value = entry
                .compiled
                .progress_value_expr
                .as_ref()
                .map(|expr| expr.eval(store, entry.item_scope_row).as_f64())
                .unwrap_or(0.0);
            let span = (max_value - min_value).max(1e-6);
            let target_ratio = ((current_value - min_value) / span).clamp(0.0, 1.0) as f32;
            let smoothed = if let Some(transition) = &entry.compiled.def.transitions {
                let speed = (delta_seconds * 1000.0 / transition.duration_ms.max(1.0)).clamp(0.0, 1.0);
                if let Some(cached) = progress_cache.get_mut(&entry.compiled.key) {
                    let next = *cached + (target_ratio - *cached) * speed;
                    *cached = next;
                    next
                } else {
                    progress_cache.insert(entry.compiled.key.clone(), target_ratio);
                    target_ratio
                }
            } else {
                target_ratio
            };

            let fill_rect = match direction {
                FillDirection::LeftToRight => [
                    physical_rect[0],
                    physical_rect[1],
                    physical_rect[2] * smoothed,
                    physical_rect[3],
                ],
                FillDirection::RightToLeft => {
                    let filled_w = physical_rect[2] * smoothed;
                    [
                        physical_rect[0] + physical_rect[2] - filled_w,
                        physical_rect[1],
                        filled_w,
                        physical_rect[3],
                    ]
                }
                FillDirection::BottomToTop => {
                    let filled_h = physical_rect[3] * smoothed;
                    [
                        physical_rect[0],
                        physical_rect[1] + physical_rect[3] - filled_h,
                        physical_rect[2],
                        filled_h,
                    ]
                }
                FillDirection::TopToBottom => [
                    physical_rect[0],
                    physical_rect[1],
                    physical_rect[2],
                    physical_rect[3] * smoothed,
                ],
            };
            if fill_rect[2] > 0.0 && fill_rect[3] > 0.0 {
                if let Some(gradient) = fill_gradient
                    && let (Some(start), Some(end)) = (
                        theme.resolve_color(&gradient.start),
                        theme.resolve_color(&gradient.end),
                    )
                {
                    out.push(make_gradient_rect(
                        fill_rect,
                        apply_opacity(start, opacity),
                        apply_opacity(end, opacity),
                        gradient.direction == GradientDirection::Horizontal,
                        radius,
                        clip_rect,
                    ));
                } else {
                    let color = fill_color
                        .as_deref()
                        .and_then(|raw| theme.resolve_color(raw))
                        .unwrap_or(0xFF4C_AF50);
                    out.push(make_solid_rect(
                        fill_rect[0],
                        fill_rect[1],
                        fill_rect[2],
                        fill_rect[3],
                        apply_opacity(color, opacity),
                        radius,
                        clip_rect,
                    ));
                }
            }
        }
        UiNodeKind::Text {
            font_size,
            align,
            wrap,
            ..
        } => {
            if let Some(text) = &entry.measured_text
                && !text.is_empty()
            {
                let size_px = font_size
                    .or(entry.style.font_size)
                    .unwrap_or(DEFAULT_FONT_SIZE)
                    * scale_factor;
                let text_color = entry
                    .style
                    .color
                    .as_deref()
                    .and_then(|raw| theme.resolve_color(raw))
                    .unwrap_or(DEFAULT_TEXT_COLOR);
                let final_color = apply_opacity(text_color, opacity);
                let glyphs = text_engine.layout_glyphs(text, size_px, physical_rect[2], *wrap);
                let align_offset_x = match align {
                    TextAlign::Left => 0.0,
                    TextAlign::Center | TextAlign::Right => {
                        let max_x = glyphs
                            .iter()
                            .map(|glyph| glyph.x + glyph.width)
                            .fold(0.0f32, f32::max);
                        if *align == TextAlign::Center {
                            ((physical_rect[2] - max_x) * 0.5).max(0.0)
                        } else {
                            (physical_rect[2] - max_x).max(0.0)
                        }
                    }
                };
                for glyph in glyphs {
                    out.push(make_text_glyph_rect(
                        [
                            physical_rect[0] + align_offset_x + glyph.x,
                            physical_rect[1] + glyph.y,
                            glyph.width,
                            glyph.height,
                        ],
                        glyph.uv_rect,
                        final_color,
                        clip_rect,
                    ));
                }
            }
        }
        UiNodeKind::Button { on_click } => {
            hit_targets.push(HitTarget {
                screen_id: screen_id.to_owned(),
                node_key: entry.compiled.key.clone(),
                rect: logical_rect,
                clip_rect: [
                    clip_rect[0] / scale_factor,
                    clip_rect[1] / scale_factor,
                    clip_rect[2] / scale_factor,
                    clip_rect[3] / scale_factor,
                ],
                kind: HitTargetKind::Button {
                    on_click: on_click.clone(),
                },
                enabled: entry.enabled,
                context_entity,
            });
        }
        UiNodeKind::Toggle { value, on_change } => {
            hit_targets.push(HitTarget {
                screen_id: screen_id.to_owned(),
                node_key: entry.compiled.key.clone(),
                rect: logical_rect,
                clip_rect: [
                    clip_rect[0] / scale_factor,
                    clip_rect[1] / scale_factor,
                    clip_rect[2] / scale_factor,
                    clip_rect[3] / scale_factor,
                ],
                kind: HitTargetKind::Toggle {
                    value_key: value.clone(),
                    on_change: on_change.clone(),
                },
                enabled: entry.enabled,
                context_entity,
            });
        }
        UiNodeKind::Slider {
            value,
            min,
            max,
            step,
            on_change,
        } => {
            hit_targets.push(HitTarget {
                screen_id: screen_id.to_owned(),
                node_key: entry.compiled.key.clone(),
                rect: logical_rect,
                clip_rect: [
                    clip_rect[0] / scale_factor,
                    clip_rect[1] / scale_factor,
                    clip_rect[2] / scale_factor,
                    clip_rect[3] / scale_factor,
                ],
                kind: HitTargetKind::Slider {
                    value_key: value.clone(),
                    min: *min,
                    max: *max,
                    step: *step,
                    on_change: on_change.clone(),
                },
                enabled: entry.enabled,
                context_entity,
            });
        }
        UiNodeKind::TextInput {
            value,
            on_change,
            on_submit,
            ..
        } => {
            hit_targets.push(HitTarget {
                screen_id: screen_id.to_owned(),
                node_key: entry.compiled.key.clone(),
                rect: logical_rect,
                clip_rect: [
                    clip_rect[0] / scale_factor,
                    clip_rect[1] / scale_factor,
                    clip_rect[2] / scale_factor,
                    clip_rect[3] / scale_factor,
                ],
                kind: HitTargetKind::TextInput {
                    value_key: value.clone(),
                    on_change: on_change.clone(),
                    on_submit: on_submit.clone(),
                },
                enabled: entry.enabled,
                context_entity,
            });
        }
        UiNodeKind::Scroll { .. } => {
            hit_targets.push(HitTarget {
                screen_id: screen_id.to_owned(),
                node_key: entry.compiled.key.clone(),
                rect: logical_rect,
                clip_rect: [
                    clip_rect[0] / scale_factor,
                    clip_rect[1] / scale_factor,
                    clip_rect[2] / scale_factor,
                    clip_rect[3] / scale_factor,
                ],
                kind: HitTargetKind::Scroll {
                    max_scroll_y: (layout.size.height - size[1]).max(0.0),
                },
                enabled: entry.enabled,
                context_entity,
            });
        }
        _ => {}
    }

    if let (Some(border_color_raw), Some(border_width)) = (
        entry.style.border_color.as_deref(),
        entry.style.border_width,
    ) && border_width > 0.0
        && let Some(border_color) = theme.resolve_color(border_color_raw)
    {
        out.push(make_border_rect(
            physical_rect,
            apply_opacity(border_color, opacity),
            radius,
            border_width * scale_factor,
            clip_rect,
        ));
    }

    let scroll_y = if matches!(entry.compiled.def.kind, UiNodeKind::Scroll { .. }) {
        input
            .scroll_offsets
            .get(&entry.compiled.key)
            .copied()
            .unwrap_or(0.0)
    } else {
        0.0
    };
    let child_origin = [origin[0], origin[1] - scroll_y];
    for child in &entry.children {
        paint_entry(
            taffy,
            theme,
            store,
            texture_atlas,
            text_engine,
            input,
            progress_cache,
            hit_targets,
            node_rects,
            out,
            screen_id,
            context_entity,
            child,
            child_origin,
            opacity,
            scale_factor,
            delta_seconds,
            clip_rect,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_store::UiValue;
    use crate::types::FLAG_UI_ATLAS;

    #[test]
    fn runtime_layouts_flex_list_and_progress_transition() {
        let bundle = UiBundle {
            screens: vec![(
                "test:screen".to_owned(),
                r##"{
                    "id": "test:screen",
                    "layer": "hud",
                    "default_open": true,
                    "root": {
                        "id": "root",
                        "type": "column",
                        "style": { "width": 400.0, "height": 300.0, "gap": 8.0 },
                        "children": [
                            {
                                "id": "bar",
                                "type": "progress_bar",
                                "value": "hp",
                                "max": "100",
                                "fill_color": "#00ff00ff",
                                "transitions": { "duration_ms": 100.0 },
                                "style": { "width": 200.0, "height": 20.0 }
                            },
                            {
                                "id": "items",
                                "type": "list",
                                "source": "rows",
                                "item_alias": "item",
                                "template": {
                                    "type": "text",
                                    "text": "{$item.name}"
                                }
                            }
                        ]
                    }
                }"##
                .to_owned(),
            )],
            ..Default::default()
        };

        let mut runtime = UiRuntime::new(512, 512);
        let warnings = runtime.load_bundle(&bundle).unwrap();
        assert!(warnings.is_empty());

        let mut row_a = UiRow::new();
        row_a.insert("name".to_owned(), UiValue::Text("Espada".to_owned()));
        let mut row_b = UiRow::new();
        row_b.insert("name".to_owned(), UiValue::Text("Pocao".to_owned()));
        runtime.data_store_mut().set("hp", UiValue::Float(100.0));
        runtime.data_store_mut().set_list("rows", vec![row_a, row_b]);

        runtime.update([400, 300], 1.0, 0.05);
        assert!(!runtime.hud_elements().is_empty());

        runtime.data_store_mut().set("hp", UiValue::Float(0.0));
        runtime.update([400, 300], 1.0, 0.05);
        let bar_element = runtime
            .hud_elements()
            .iter()
            .find(|element| element.color == 0xFF00_FF00)
            .expect("expected progress bar element");
        assert!(bar_element.pos_size[2] > 0.0 && bar_element.pos_size[2] < 200.0);
    }

    #[test]
    fn runtime_emits_nine_slice_elements() {
        let mut out = Vec::new();
        emit_nine_slice(
            &mut out,
            [0.0, 0.0, 100.0, 60.0],
            [0.0, 0.0, 0.5, 0.5],
            [64.0, 64.0],
            [8.0, 8.0, 8.0, 8.0],
            0xFFFF_FFFF,
            [0.0, 0.0, 800.0, 600.0],
        );
        assert_eq!(out.len(), 9);
        assert!(out.iter().all(|element| element.flags == FLAG_UI_ATLAS));
    }
}
