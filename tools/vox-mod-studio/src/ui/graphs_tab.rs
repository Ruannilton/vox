use std::collections::{BTreeSet, HashMap};

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::label::Label;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use vox_vpack::{
    CompiledGraphStats, NOISE_GRAPH_MAX_REGISTERS, NoiseConnection, NoiseGraphDocument,
    NoiseGraphNode, NoiseNodeKind, compile_noise_graphs,
};

use crate::gl_renderer::OrbitCamera;
use crate::model::WorldgenGraphAsset;
use crate::ui::app_shell::{
    DragMode, GraphCenterView, GraphClipboard, GraphQuickAddMenu, NumberFieldTarget,
    PendingGraphPin, VoxModStudioApp,
};
use crate::ui::controls::{
    SearchableOption, render_number_field, render_searchable_select,
};

const NODE_WIDTH: f32 = 204.0;
const NODE_HEADER_HEIGHT: f32 = 28.0;
const PIN_ROW_HEIGHT: f32 = 22.0;
const NODE_DATA_BOX_MIN_HEIGHT: f32 = 40.0;
const BEZIER_SEGMENTS: usize = 24;
const QUICK_ADD_MENU_WIDTH: f32 = 228.0;
const QUICK_ADD_MENU_MAX_HEIGHT: f32 = 280.0;
const RIGHT_CLICK_DRAG_THRESHOLD: f32 = 6.0;
const NODE_PALETTE: &[(&str, NoiseNodeKind, u32)] = &[
    ("Noise 2D", NoiseNodeKind::Noise2D, 0x2563eb),
    ("Constante", NoiseNodeKind::Constant, 0x4b5563),
    ("Contexto", NoiseNodeKind::ContextInput, 0x0f766e),
    ("Noise 3D", NoiseNodeKind::Noise3D, 0x0369a1),
    ("Domain Warp 3D", NoiseNodeKind::DomainWarp3D, 0x0e7490),
    ("Math Unary", NoiseNodeKind::MathUnary, 0x7c3aed),
    ("Math Binary", NoiseNodeKind::MathBinary, 0x7c3aed),
    ("Interpolate", NoiseNodeKind::Interpolate, 0x9333ea),
    ("Remap", NoiseNodeKind::Remap, 0x9333ea),
    ("Threshold Gate", NoiseNodeKind::ThresholdGate, 0x9333ea),
    ("Smooth Select", NoiseNodeKind::SmoothSelect, 0x9333ea),
    ("Clamp", NoiseNodeKind::Clamp, 0x7c3aed),
    ("Terrace", NoiseNodeKind::Terrace, 0xa855f7),
    ("Domain Warp", NoiseNodeKind::DomainWarp, 0xd97706),
    ("Subgrafo", NoiseNodeKind::SubGraph, 0x0891b2),
    ("Output", NoiseNodeKind::Output, 0x059669),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PinDataType {
    Float,
    Vec2,
    Mask,
}

pub fn noise_type_options() -> Vec<SearchableOption> {
    vec![
        SearchableOption::new("0", "Simplex 2D"),
        SearchableOption::new("1", "Perlin 2D"),
        SearchableOption::new("2", "Value 2D"),
        SearchableOption::new("3", "Cellular / Worley"),
    ]
}

pub fn preview_mode_options() -> Vec<SearchableOption> {
    vec![
        SearchableOption::new("isolated", "Grafo Isolado"),
        SearchableOption::new("world", "Mundo Topográfico"),
    ]
}

pub fn sub_op_options_for_kind(kind: NoiseNodeKind) -> Vec<SearchableOption> {
    match kind {
        NoiseNodeKind::Noise2D | NoiseNodeKind::Noise3D => vec![
            SearchableOption::new("0", "Single"),
            SearchableOption::new("1", "FBM"),
            SearchableOption::new("2", "Ridged"),
            SearchableOption::new("3", "Billow"),
        ],
        NoiseNodeKind::MathUnary => vec![
            SearchableOption::new("0", "Abs"),
            SearchableOption::new("1", "Neg"),
            SearchableOption::new("2", "Sqrt"),
            SearchableOption::new("3", "Square"),
            SearchableOption::new("4", "Sin"),
            SearchableOption::new("5", "Cos"),
            SearchableOption::new("6", "Floor"),
            SearchableOption::new("7", "Fract"),
            SearchableOption::new("8", "OneMinus"),
            SearchableOption::new("9", "Smoothstep01"),
        ],
        NoiseNodeKind::MathBinary => vec![
            SearchableOption::new("0", "Add"),
            SearchableOption::new("1", "Sub"),
            SearchableOption::new("2", "Mul"),
            SearchableOption::new("3", "Div"),
            SearchableOption::new("4", "Min"),
            SearchableOption::new("5", "Max"),
            SearchableOption::new("6", "Pow"),
            SearchableOption::new("7", "Step"),
        ],
        NoiseNodeKind::ContextInput => vec![
            SearchableOption::new("0", "Raw X"),
            SearchableOption::new("1", "Raw Z"),
            SearchableOption::new("2", "Warped X"),
            SearchableOption::new("3", "Warped Z"),
            SearchableOption::new("4", "Base Height"),
            SearchableOption::new("5", "Eroded Height"),
            SearchableOption::new("6", "Temperature"),
            SearchableOption::new("7", "Humidity"),
            SearchableOption::new("8", "World Y"),
            SearchableOption::new("9", "Depth"),
            SearchableOption::new("10", "Column Height"),
        ],
        _ => vec![SearchableOption::new("0", "Padrão")],
    }
}

pub fn render_graphs_tab(
    app: &mut VoxModStudioApp,
    _window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let selected_graph_index = app.selected_graph_index;
    let current_graph = app.project.worldgen_graphs.get(selected_graph_index).cloned();

    let documents: Vec<NoiseGraphDocument> = app
        .project
        .worldgen_graphs
        .iter()
        .map(|graph| graph.document.clone())
        .collect();
    let compile_result = if documents.is_empty() {
        None
    } else {
        Some(compile_noise_graphs(&documents))
    };

    let (hud_text, hud_is_error) = match (&compile_result, &current_graph) {
        (Some(Ok(compiled)), Some(graph)) => {
            let stats = compiled
                .graph_ids
                .iter()
                .position(|id| id == &graph.document.id)
                .and_then(|idx| compiled.stats.get(idx))
                .copied()
                .unwrap_or(CompiledGraphStats::default());
            (
                format!(
                    "Ops: {} | Regs: {} / {} | Noise Samples: {} | Status: OK | Zoom: {}%",
                    stats.op_count,
                    stats.registers_used,
                    NOISE_GRAPH_MAX_REGISTERS,
                    stats.noise_samples,
                    (app.graph_canvas_zoom * 100.0).round() as i32
                ),
                false,
            )
        }
        (Some(Err(err)), _) => (format!("Erro de compilação: {}", err), true),
        _ => (
            format!(
                "Ops: 0 | Regs: 0 / {} | Noise Samples: 0 | Nenhum grafo selecionado | Zoom: {}%",
                NOISE_GRAPH_MAX_REGISTERS,
                (app.graph_canvas_zoom * 100.0).round() as i32
            ),
            false,
        ),
    };

    let center_element = match app.graph_center_view {
        GraphCenterView::NodeEditor => render_center_canvas(
            app,
            current_graph.as_ref(),
            &hud_text,
            hud_is_error,
            &theme,
            cx,
        )
        .into_any_element(),
        GraphCenterView::Voxel3D => render_center_voxel_3d(app, &theme, cx).into_any_element(),
        GraphCenterView::Map2D => render_center_map_2d(app, &theme, cx).into_any_element(),
    };

    div()
        .flex()
        .flex_1()
        .size_full()
        .min_h_0()
        .gap_3()
        .p_3()
        .overflow_hidden()
        .child(render_left_sidebar(app, selected_graph_index, &theme, cx))
        .child(center_element)
        .child(render_right_panel(app, current_graph.as_ref(), &theme, cx))
}

pub(crate) fn node_has_output(kind: NoiseNodeKind) -> bool {
    kind != NoiseNodeKind::Output
}

pub(crate) fn input_pins_for_kind(kind: NoiseNodeKind) -> Vec<(&'static str, PinDataType)> {
    match kind {
        NoiseNodeKind::Constant | NoiseNodeKind::ContextInput | NoiseNodeKind::Noise2D => vec![],
        NoiseNodeKind::MathUnary
        | NoiseNodeKind::Remap
        | NoiseNodeKind::ThresholdGate
        | NoiseNodeKind::Clamp
        | NoiseNodeKind::Terrace
        | NoiseNodeKind::Output => vec![("In", PinDataType::Float)],
        NoiseNodeKind::MathBinary => vec![("A", PinDataType::Float), ("B", PinDataType::Float)],
        NoiseNodeKind::Interpolate => vec![
            ("A", PinDataType::Float),
            ("B", PinDataType::Float),
            ("Alpha", PinDataType::Mask),
        ],
        NoiseNodeKind::SmoothSelect => vec![
            ("Sel", PinDataType::Mask),
            ("Low", PinDataType::Float),
            ("High", PinDataType::Float),
        ],
        NoiseNodeKind::DomainWarp => vec![("Warp", PinDataType::Vec2)],
        NoiseNodeKind::DomainWarp3D => vec![
            ("X", PinDataType::Float),
            ("Y", PinDataType::Float),
            ("Z", PinDataType::Float),
        ],
        NoiseNodeKind::Noise3D => vec![
            ("X", PinDataType::Float),
            ("Y", PinDataType::Float),
            ("Z", PinDataType::Float),
        ],
        NoiseNodeKind::SubGraph => vec![("Ctx", PinDataType::Float)],
    }
}

pub(crate) fn filtered_quick_add_node_kinds(
    pending_pin: Option<PendingGraphPin>,
    filter: &str,
) -> Vec<(&'static str, NoiseNodeKind, u32)> {
    let needle = filter.trim().to_lowercase();
    NODE_PALETTE
        .iter()
        .copied()
        .filter(|(label, kind, _)| {
            let compatible = match pending_pin {
                Some(PendingGraphPin::Output { .. }) => !input_pins_for_kind(*kind).is_empty(),
                Some(PendingGraphPin::Input { .. }) => node_has_output(*kind),
                None => true,
            };
            compatible && (needle.is_empty() || label.to_lowercase().contains(&needle))
        })
        .collect()
}

pub(crate) fn copy_nodes_to_clipboard(
    document: &NoiseGraphDocument,
    selected_ids: &BTreeSet<u32>,
) -> Option<GraphClipboard> {
    if selected_ids.is_empty() {
        return None;
    }
    let nodes: Vec<NoiseGraphNode> = document
        .nodes
        .iter()
        .filter(|node| selected_ids.contains(&node.id))
        .cloned()
        .collect();
    if nodes.is_empty() {
        return None;
    }
    let connections: Vec<NoiseConnection> = document
        .connections
        .iter()
        .filter(|conn| selected_ids.contains(&conn.from_node) && selected_ids.contains(&conn.to_node))
        .cloned()
        .collect();
    Some(GraphClipboard { nodes, connections })
}

pub(crate) fn paste_clipboard_into_document(
    document: &mut NoiseGraphDocument,
    clipboard: &GraphClipboard,
    offset: [f32; 2],
) -> Vec<u32> {
    let mut next_id = document.nodes.iter().map(|node| node.id).max().unwrap_or(0) + 1;
    let mut id_map: HashMap<u32, u32> = HashMap::new();
    let mut new_ids = Vec::with_capacity(clipboard.nodes.len());

    for original in &clipboard.nodes {
        let assigned_id = next_id;
        next_id += 1;
        id_map.insert(original.id, assigned_id);
        let mut cloned = original.clone();
        cloned.id = assigned_id;
        cloned.position[0] += offset[0];
        cloned.position[1] += offset[1];
        document.nodes.push(cloned);
        new_ids.push(assigned_id);
    }

    for conn in &clipboard.connections {
        if let (Some(&new_from), Some(&new_to)) =
            (id_map.get(&conn.from_node), id_map.get(&conn.to_node))
        {
            document.connections.push(NoiseConnection {
                from_node: new_from,
                to_node: new_to,
                to_slot: conn.to_slot,
            });
        }
    }

    new_ids
}

pub(crate) fn delete_nodes_from_document(
    document: &mut NoiseGraphDocument,
    selected_ids: &BTreeSet<u32>,
) {
    if selected_ids.is_empty() {
        return;
    }
    document
        .nodes
        .retain(|node| !selected_ids.contains(&node.id));
    document.connections.retain(|conn| {
        !selected_ids.contains(&conn.from_node) && !selected_ids.contains(&conn.to_node)
    });
}

pub(crate) fn nodes_in_selection_box(
    document: &NoiseGraphDocument,
    box_min: [f32; 2],
    box_max: [f32; 2],
) -> BTreeSet<u32> {
    let min_x = box_min[0].min(box_max[0]);
    let max_x = box_min[0].max(box_max[0]);
    let min_y = box_min[1].min(box_max[1]);
    let max_y = box_min[1].max(box_max[1]);

    let mut result = BTreeSet::new();
    for node in &document.nodes {
        let node_min_x = node.position[0];
        let node_max_x = node.position[0] + NODE_WIDTH;
        let node_min_y = node.position[1];
        let node_max_y = node.position[1] + estimate_node_height(node.kind);
        let overlaps = node_max_x >= min_x
            && node_min_x <= max_x
            && node_max_y >= min_y
            && node_min_y <= max_y;
        if overlaps {
            result.insert(node.id);
        }
    }
    result
}

pub fn create_template_graph_document(mod_id: &str, name: &str, template: &str) -> NoiseGraphDocument {
    let graph_id = format!("{}:{}", mod_id, name);
    match template {
        "erosion" => NoiseGraphDocument {
            id: graph_id,
            seed_salt: 2002,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::ContextInput,
                    position: [60.0, 80.0],
                    sub_op: 4,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 2,
                    kind: NoiseNodeKind::Noise2D,
                    position: [60.0, 240.0],
                    sub_op: 1,
                    seed_offset: 41,
                    noise_type: 0,
                    octaves: 3,
                    param0: 0.0025,
                    param1: 2.0,
                    param2: 0.5,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 3,
                    kind: NoiseNodeKind::Remap,
                    position: [310.0, 240.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: -1.0,
                    param1: 1.0,
                    param2: 0.35,
                    param3: 1.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 4,
                    kind: NoiseNodeKind::MathBinary,
                    position: [560.0, 150.0],
                    sub_op: 2,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 5,
                    kind: NoiseNodeKind::Output,
                    position: [810.0, 150.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
            ],
            connections: vec![
                NoiseConnection {
                    from_node: 2,
                    to_node: 3,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 1,
                    to_node: 4,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 3,
                    to_node: 4,
                    to_slot: 1,
                },
                NoiseConnection {
                    from_node: 4,
                    to_node: 5,
                    to_slot: 0,
                },
            ],
        },
        "climate" => NoiseGraphDocument {
            id: graph_id,
            seed_salt: 3003,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::Noise2D,
                    position: [80.0, 120.0],
                    sub_op: 1,
                    seed_offset: 101,
                    noise_type: 0,
                    octaves: 3,
                    param0: 0.0008,
                    param1: 2.0,
                    param2: 0.5,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 2,
                    kind: NoiseNodeKind::Output,
                    position: [360.0, 120.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
            ],
            connections: vec![NoiseConnection {
                from_node: 1,
                to_node: 2,
                to_slot: 0,
            }],
        },
        _ => NoiseGraphDocument {
            id: graph_id,
            seed_salt: 1001,
            default_value: 0.0,
            nodes: vec![
                NoiseGraphNode {
                    id: 1,
                    kind: NoiseNodeKind::Noise2D,
                    position: [80.0, 100.0],
                    sub_op: 1,
                    seed_offset: 11,
                    noise_type: 0,
                    octaves: 4,
                    param0: 0.002,
                    param1: 2.0,
                    param2: 0.5,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 2,
                    kind: NoiseNodeKind::Remap,
                    position: [340.0, 100.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: -1.0,
                    param1: 1.0,
                    param2: -0.5,
                    param3: 1.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
                NoiseGraphNode {
                    id: 3,
                    kind: NoiseNodeKind::Output,
                    position: [600.0, 100.0],
                    sub_op: 0,
                    seed_offset: 0,
                    noise_type: 0,
                    octaves: 1,
                    param0: 0.0,
                    param1: 0.0,
                    param2: 0.0,
                    param3: 0.0,
                    extra0: 0,
                    extra1: 0,
                    subgraph_id: None,
                },
            ],
            connections: vec![
                NoiseConnection {
                    from_node: 1,
                    to_node: 2,
                    to_slot: 0,
                },
                NoiseConnection {
                    from_node: 2,
                    to_node: 3,
                    to_slot: 0,
                },
            ],
        },
    }
}

pub fn default_node_for_kind(id: u32, kind: NoiseNodeKind, position: [f32; 2]) -> NoiseGraphNode {
    match kind {
        NoiseNodeKind::Constant => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.5,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::ContextInput => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 4,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.0,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::Noise2D => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 1,
            seed_offset: id.wrapping_mul(17),
            noise_type: 0,
            octaves: 4,
            param0: 0.003,
            param1: 2.0,
            param2: 0.5,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::Remap => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: -1.0,
            param1: 1.0,
            param2: 0.0,
            param3: 1.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::Interpolate => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.5,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::DomainWarp => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: id.wrapping_mul(29),
            noise_type: 0,
            octaves: 2,
            param0: 0.004,
            param1: 24.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::ThresholdGate => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.0,
            param1: 0.1,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::SmoothSelect => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.0,
            param1: 0.15,
            param2: 0.0,
            param3: 1.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::Clamp => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: -1.0,
            param1: 1.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::Terrace => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 4.0,
            param1: 0.25,
            param2: 0.0,
            param3: 1.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::MathUnary => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.0,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::MathBinary => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.0,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::SubGraph => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.0,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::Noise3D => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 1,
            seed_offset: id.wrapping_mul(19),
            noise_type: 0,
            octaves: 2,
            param0: 0.015,
            param1: 2.0,
            param2: 0.5,
            param3: 1.5,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::DomainWarp3D => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: id.wrapping_mul(31),
            noise_type: 0,
            octaves: 2,
            param0: 0.01,
            param1: 8.0,
            param2: 2.0,
            param3: 0.5,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
        NoiseNodeKind::Output => NoiseGraphNode {
            id,
            kind,
            position,
            sub_op: 0,
            seed_offset: 0,
            noise_type: 0,
            octaves: 1,
            param0: 0.0,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            extra0: 0,
            extra1: 0,
            subgraph_id: None,
        },
    }
}

fn render_left_sidebar(
    app: &mut VoxModStudioApp,
    selected_graph_index: usize,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let mut graph_list = div()
        .id("worldgen-graphs-list")
        .flex()
        .flex_col()
        .gap_1()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll();

    for (index, graph) in app.project.worldgen_graphs.iter().enumerate() {
        let is_selected = index == selected_graph_index;
        let label_text = if graph.dirty {
            format!("{} *", graph.document.id)
        } else {
            graph.document.id.clone()
        };
        let row_bg = if is_selected {
            crate::ui::theme::studio_selection_bg()
        } else {
            crate::ui::theme::studio_raised()
        };
        graph_list = graph_list.child(
            div()
                .id(SharedString::from(format!("graph-item-{}", index)))
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(row_bg)
                .border_1()
                .border_color(if is_selected {
                    crate::ui::theme::studio_accent()
                } else {
                    crate::ui::theme::studio_border()
                })
                .text_xs()
                .text_color(crate::ui::theme::studio_text())
                .cursor_pointer()
                .child(label_text)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.select_worldgen_graph(index, window, cx);
                    }),
                ),
        );
    }

    let mut palette_box = div().flex().flex_col().gap_1();
    for (idx, (label, kind, accent_hex)) in NODE_PALETTE.iter().enumerate() {
        let kind_copy = *kind;
        let label_text = (*label).to_string();
        let accent = *accent_hex;
        palette_box = palette_box.child(
            div()
                .id(SharedString::from(format!("add-node-{}", idx)))
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(crate::ui::theme::studio_raised())
                .border_1()
                .border_color(crate::ui::theme::studio_border())
                .text_xs()
                .text_color(crate::ui::theme::studio_text())
                .cursor_pointer()
                .hover(|style| style.bg(crate::ui::theme::studio_raised_hover()))
                .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(accent)))
                .child(format!("+ {}", label_text))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.add_node_to_selected_graph(kind_copy, window, cx);
                    }),
                ),
        );
    }

    div()
        .w(px(236.0))
        .h_full()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .rounded_md()
        .bg(theme.secondary)
        .border_1()
        .border_color(theme.border)
        .child(Label::new("Grafos de Worldgen").text_sm())
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .child(
                    Button::new("new-graph-terrain")
                        .label("+ Terreno")
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_new_worldgen_graph("terrain", window, cx);
                        })),
                )
                .child(
                    Button::new("new-graph-erosion")
                        .label("+ Erosão")
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_new_worldgen_graph("erosion", window, cx);
                        })),
                )
                .child(
                    Button::new("new-graph-climate")
                        .label("+ Clima")
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_new_worldgen_graph("climate", window, cx);
                        })),
                )
                .child(
                    Button::new("save-graph-btn")
                        .label("Salvar")
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save_selected_worldgen_graph();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("delete-graph-btn")
                        .label("Remover")
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.delete_selected_worldgen_graph(window, cx);
                        })),
                ),
        )
        .child(graph_list)
        .child(div().h(px(1.0)).bg(theme.border))
        .child(Label::new("Paleta de Nós").text_sm())
        .child(
            div()
                .id("graph-node-palette-scroll")
                .flex()
                .flex_col()
                .max_h(px(310.0))
                .overflow_y_scroll()
                .child(palette_box),
        )
}

fn render_center_canvas(
    app: &mut VoxModStudioApp,
    current_graph: Option<&WorldgenGraphAsset>,
    hud_text: &str,
    hud_is_error: bool,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let pan = app.graph_canvas_pan;
    let zoom = app.graph_canvas_zoom;
    let selected_node_ids = app.selected_graph_node_ids.clone();
    let pending_pin = app.graph_pending_pin;
    let cursor_canvas = app.graph_cursor_canvas_pos;
    let selection_box = app.graph_selection_box;
    let quick_add_menu = app.graph_quick_add_menu;
    let has_clipboard = app.graph_clipboard.is_some();

    let hud_bg = if hud_is_error {
        crate::ui::theme::studio_surface()
    } else {
        crate::ui::theme::studio_surface()
    };
    let hud_fg = if hud_is_error {
        crate::ui::theme::studio_danger()
    } else {
        crate::ui::theme::studio_text()
    };

    let nodes_for_wires = current_graph
        .map(|g| g.document.nodes.clone())
        .unwrap_or_default();
    let conns_for_wires = current_graph
        .map(|g| g.document.connections.clone())
        .unwrap_or_default();

    let app_entity = cx.entity().clone();
    let wires_canvas = gpui::canvas(
        move |bounds, _window, cx| {
            app_entity.update(cx, |this, _| {
                this.graph_canvas_bounds = bounds;
            });
            bounds
        },
        move |bounds, _, window, _cx| {
            paint_canvas_grid(bounds, pan, zoom, window);

            for conn in &conns_for_wires {
                let Some(from_node) = nodes_for_wires.iter().find(|n| n.id == conn.from_node)
                else {
                    continue;
                };
                let Some(to_node) = nodes_for_wires.iter().find(|n| n.id == conn.to_node) else {
                    continue;
                };
                let start_local = output_pin_screen_pos(from_node, pan, zoom);
                let end_local = input_pin_screen_pos(to_node, conn.to_slot as usize, pan, zoom);
                let start = point(
                    bounds.origin.x + px(start_local[0]),
                    bounds.origin.y + px(start_local[1]),
                );
                let end = point(
                    bounds.origin.x + px(end_local[0]),
                    bounds.origin.y + px(end_local[1]),
                );
                let wire_color = pin_type_color(output_pin_type(from_node.kind));
                paint_bezier_wire(start, end, wire_color, (2.2 * zoom).clamp(1.2, 3.5), window);
            }

            if let (Some(pending), Some(cursor_pos)) = (pending_pin, cursor_canvas) {
                match pending {
                    PendingGraphPin::Output { node_id } => {
                        if let Some(from_node) = nodes_for_wires.iter().find(|n| n.id == node_id) {
                            let start_local = output_pin_screen_pos(from_node, pan, zoom);
                            let start = point(
                                bounds.origin.x + px(start_local[0]),
                                bounds.origin.y + px(start_local[1]),
                            );
                            let end = point(
                                bounds.origin.x + px(cursor_pos[0]),
                                bounds.origin.y + px(cursor_pos[1]),
                            );
                            paint_bezier_wire(
                            start,
                            end,
                            crate::ui::theme::studio_info().into(),
                            2.5,
                            window,
                        );
                        }
                    }
                    PendingGraphPin::Input { node_id, slot } => {
                        if let Some(to_node) = nodes_for_wires.iter().find(|n| n.id == node_id) {
                            let end_local =
                                input_pin_screen_pos(to_node, slot as usize, pan, zoom);
                            let start = point(
                                bounds.origin.x + px(cursor_pos[0]),
                                bounds.origin.y + px(cursor_pos[1]),
                            );
                            let end = point(
                                bounds.origin.x + px(end_local[0]),
                                bounds.origin.y + px(end_local[1]),
                            );
                            paint_bezier_wire(
                            start,
                            end,
                            crate::ui::theme::studio_info().into(),
                            2.5,
                            window,
                        );
                        }
                    }
                }
            }

            if let Some((box_start, box_end)) = selection_box {
                paint_selection_box(bounds, box_start, box_end, window);
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full();

    let mut canvas_area = div()
        .id("graph-dag-canvas")
        .relative()
        .flex_1()
        .size_full()
        .min_h_0()
        .rounded_md()
        .bg(crate::ui::theme::studio_field())
        .border_1()
        .border_color(theme.border)
        .overflow_hidden()
        .child(wires_canvas)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                this.graph_quick_add_menu = None;
                let local_pos = [
                    f32::from(event.position.x - this.graph_canvas_bounds.origin.x),
                    f32::from(event.position.y - this.graph_canvas_bounds.origin.y),
                ];
                if event.modifiers.shift {
                    this.drag_mode = DragMode::BoxSelectGraphNodes;
                    this.graph_selection_box = Some((local_pos, local_pos));
                    this.last_pointer_pos = Some(event.position);
                } else {
                    this.drag_mode = DragMode::PanGraphCanvas;
                    this.last_pointer_pos = Some(event.position);
                    this.graph_pending_pin = None;
                }
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                this.graph_quick_add_menu = None;
                this.drag_mode = DragMode::PanGraphCanvas;
                this.last_pointer_pos = Some(event.position);
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                this.graph_quick_add_menu = None;
                this.drag_mode = DragMode::PanGraphCanvas;
                this.last_pointer_pos = Some(event.position);
                this.graph_right_press_pos = Some(event.position);
                cx.notify();
            }),
        )
        .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
            let delta_y = match event.delta {
                ScrollDelta::Lines(d) => d.y * 0.12,
                ScrollDelta::Pixels(d) => f32::from(d.y) * 0.002,
            };
            if delta_y.abs() > 1e-4 {
                let factor = (1.0 + delta_y).clamp(0.75, 1.35);
                let anchor = [
                    f32::from(event.position.x - this.graph_canvas_bounds.origin.x),
                    f32::from(event.position.y - this.graph_canvas_bounds.origin.y),
                ];
                this.set_graph_canvas_zoom(this.graph_canvas_zoom * factor, Some(anchor));
                cx.notify();
            }
        }))
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
            let local_pos = [
                f32::from(event.position.x - this.graph_canvas_bounds.origin.x),
                f32::from(event.position.y - this.graph_canvas_bounds.origin.y),
            ];
            if this.graph_pending_pin.is_some() {
                this.graph_cursor_canvas_pos = Some(local_pos);
                cx.notify();
            }
            if let Some(last) = this.last_pointer_pos {
                let dx = f32::from(event.position.x - last.x);
                let dy = f32::from(event.position.y - last.y);
                match this.drag_mode {
                    DragMode::DragGraphNode => {
                        let inv_zoom = 1.0 / this.graph_canvas_zoom.max(0.01);
                        let move_x = dx * inv_zoom;
                        let move_y = dy * inv_zoom;
                        this.move_selected_graph_nodes(move_x, move_y);
                        this.last_pointer_pos = Some(event.position);
                        cx.notify();
                    }
                    DragMode::PanGraphCanvas => {
                        this.graph_canvas_pan[0] += dx;
                        this.graph_canvas_pan[1] += dy;
                        this.last_pointer_pos = Some(event.position);
                        cx.notify();
                    }
                    DragMode::BoxSelectGraphNodes => {
                        if let Some((start, _)) = this.graph_selection_box {
                            this.graph_selection_box = Some((start, local_pos));
                        }
                        this.last_pointer_pos = Some(event.position);
                        cx.notify();
                    }
                    _ => {}
                }
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                if this.drag_mode == DragMode::BoxSelectGraphNodes {
                    if let Some((start, end)) = this.graph_selection_box.take() {
                        let inv_zoom = 1.0 / this.graph_canvas_zoom.max(0.01);
                        let world_start = [
                            (start[0] - this.graph_canvas_pan[0]) * inv_zoom,
                            (start[1] - this.graph_canvas_pan[1]) * inv_zoom,
                        ];
                        let world_end = [
                            (end[0] - this.graph_canvas_pan[0]) * inv_zoom,
                            (end[1] - this.graph_canvas_pan[1]) * inv_zoom,
                        ];
                        this.select_graph_nodes_in_box(world_start, world_end, window, cx);
                    }
                    this.drag_mode = DragMode::None;
                    this.last_pointer_pos = None;
                    cx.notify();
                } else if matches!(
                    this.drag_mode,
                    DragMode::DragGraphNode | DragMode::PanGraphCanvas
                ) {
                    this.drag_mode = DragMode::None;
                    this.last_pointer_pos = None;
                    cx.notify();
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Middle,
            cx.listener(|this, _, _, cx| {
                if this.drag_mode == DragMode::PanGraphCanvas {
                    this.drag_mode = DragMode::None;
                    this.last_pointer_pos = None;
                    cx.notify();
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Right,
            cx.listener(|this, event: &MouseUpEvent, window, cx| {
                let press_pos = this.graph_right_press_pos.take();
                if this.drag_mode == DragMode::PanGraphCanvas {
                    this.drag_mode = DragMode::None;
                    this.last_pointer_pos = None;
                }
                if let Some(start) = press_pos {
                    let dx = f32::from(event.position.x - start.x);
                    let dy = f32::from(event.position.y - start.y);
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist <= RIGHT_CLICK_DRAG_THRESHOLD {
                        let local_pos = [
                            f32::from(event.position.x - this.graph_canvas_bounds.origin.x),
                            f32::from(event.position.y - this.graph_canvas_bounds.origin.y),
                        ];
                        this.open_graph_quick_add_menu(local_pos, window, cx);
                        return;
                    }
                }
                cx.notify();
            }),
        );

    if let Some(graph) = current_graph {
        for node in &graph.document.nodes {
            canvas_area = canvas_area.child(render_node_card(
                node,
                &graph.document.connections,
                pan,
                zoom,
                selected_node_ids.contains(&node.id),
                pending_pin,
                cx,
            ));
        }
    }

    if let Some(menu) = quick_add_menu {
        canvas_area = canvas_area.child(render_quick_add_menu(
            app,
            menu,
            app.graph_canvas_bounds,
            theme,
            cx,
        ));
    }

    let mut hud_actions = div().flex().flex_row().items_center().gap_1();
    if !selected_node_ids.is_empty() {
        hud_actions = hud_actions
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(crate::ui::theme::studio_selection_bg())
                    .text_xs()
                    .text_color(crate::ui::theme::studio_info())
                    .child(format!("{} sel.", selected_node_ids.len())),
            )
            .child(
                Button::new("graph-sel-copy")
                    .label("Copiar")
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.copy_selected_graph_nodes();
                        cx.notify();
                    })),
            );
    }
    if has_clipboard {
        hud_actions = hud_actions.child(
            Button::new("graph-sel-paste")
                .label("Colar")
                .ghost()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.paste_graph_nodes(window, cx);
                })),
        );
    }
    if !selected_node_ids.is_empty() {
        hud_actions = hud_actions
            .child(
                Button::new("graph-sel-dup")
                    .label("Duplicar")
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.duplicate_selected_graph_nodes(window, cx);
                    })),
            )
            .child(
                Button::new("graph-sel-del")
                    .label("Excluir")
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.delete_selected_graph_nodes(window, cx);
                    })),
            );
    }
    hud_actions = hud_actions
        .child(
            Button::new("graph-zoom-out")
                .label("-")
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_graph_canvas_zoom(this.graph_canvas_zoom / 1.2, None);
                    cx.notify();
                })),
        )
        .child(
            Button::new("graph-zoom-in")
                .label("+")
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_graph_canvas_zoom(this.graph_canvas_zoom * 1.2, None);
                    cx.notify();
                })),
        )
        .child(
            Button::new("graph-zoom-reset")
                .label("100%")
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.graph_canvas_zoom = 1.0;
                    cx.notify();
                })),
        )
        .child(
            Button::new("graph-frame-btn")
                .label("Enquadrar")
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.frame_graph_canvas();
                    cx.notify();
                })),
        );

    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(hud_bg)
                .border_1()
                .border_color(if hud_is_error {
                    Hsla::from(crate::ui::theme::studio_danger())
                } else {
                    theme.border
                })
                .child(div().text_xs().text_color(hud_fg).child(hud_text.to_string()))
                .child(hud_actions),
        )
        .child(canvas_area)
}

fn render_quick_add_menu(
    app: &mut VoxModStudioApp,
    menu: GraphQuickAddMenu,
    canvas_bounds: Bounds<Pixels>,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let filter_text = app
        .graph_quick_add_filter_input
        .read(cx)
        .value()
        .to_string();
    let options = filtered_quick_add_node_kinds(menu.pending_pin, &filter_text);

    let canvas_w = f32::from(canvas_bounds.size.width).max(QUICK_ADD_MENU_WIDTH + 16.0);
    let canvas_h = f32::from(canvas_bounds.size.height).max(QUICK_ADD_MENU_MAX_HEIGHT + 16.0);
    let left = menu.canvas_pos[0].clamp(8.0, (canvas_w - QUICK_ADD_MENU_WIDTH - 8.0).max(8.0));
    let top = menu.canvas_pos[1].clamp(8.0, (canvas_h - QUICK_ADD_MENU_MAX_HEIGHT - 8.0).max(8.0));

    let header_title = match menu.pending_pin {
        Some(PendingGraphPin::Output { node_id }) => format!("Conectar saída #{} ->", node_id),
        Some(PendingGraphPin::Input { node_id, slot }) => {
            format!("Conectar -> entrada #{}[{}]", node_id, slot)
        }
        None => "Adicionar Nó".to_string(),
    };

    let mut list = div()
        .id("graph-quick-add-list")
        .flex()
        .flex_col()
        .gap_0p5()
        .max_h(px(200.0))
        .overflow_y_scroll();

    if options.is_empty() {
        list = list.child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(crate::ui::theme::studio_muted())
                .child("Nenhum nó compatível"),
        );
    } else {
        for (idx, (label, kind, accent)) in options.into_iter().enumerate() {
            list = list.child(
                div()
                    .id(SharedString::from(format!("quick-add-item-{}", idx)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(crate::ui::theme::studio_text())
                    .hover(|s| s.bg(crate::ui::theme::studio_raised_hover()))
                    .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(rgb(accent)))
                    .child(label.to_string())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.spawn_graph_node_from_quick_menu(kind, window, cx);
                        }),
                    ),
            );
        }
    }

    div()
        .id("graph-quick-add-popup")
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(QUICK_ADD_MENU_WIDTH))
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .rounded_md()
        .bg(crate::ui::theme::studio_surface())
        .border_1()
        .border_color(theme.border)
        .shadow_lg()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
            }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(div().text_xs().text_color(crate::ui::theme::studio_info()).child(header_title))
                .child(
                    Button::new("graph-quick-add-close")
                        .label("×")
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_graph_quick_add_menu(cx);
                        })),
                ),
        )
        .child(Input::new(&app.graph_quick_add_filter_input))
        .child(list)
}

fn render_center_voxel_3d(
    app: &mut VoxModStudioApp,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(crate::ui::theme::studio_surface())
                .border_1()
                .border_color(theme.border)
                .child(Label::new("Preview 3D Voxel (128x128)").text_sm())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("graph-center-3d-reset-cam")
                                .label("Reset câmera")
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.graph_chunk_camera = OrbitCamera::for_biome_chunk_128();
                                    this.graph_chunk_render_dirty = true;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("graph-center-3d-back")
                                .label("⇄ Voltar para Nós")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_graph_center_view(GraphCenterView::NodeEditor, cx);
                                })),
                        ),
                ),
        )
        .child(render_graph_voxel_3d_viewport(app, theme, None, cx))
}

fn render_center_map_2d(
    app: &mut VoxModStudioApp,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let stats_text = match app.last_graph_preview_stats {
        Some((min_v, max_v, mean_v)) => {
            format!("Mín: {:.3} | Máx: {:.3} | Média: {:.3}", min_v, max_v, mean_v)
        }
        None => "Sem preview compilado".to_string(),
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(crate::ui::theme::studio_surface())
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(Label::new("Mapa 2D & Corte Transversal 1D").text_sm())
                        .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child(stats_text)),
                )
                .child(
                    Button::new("graph-center-2d-back")
                        .label("⇄ Voltar para Nós")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_graph_center_view(GraphCenterView::NodeEditor, cx);
                        })),
                ),
        )
        .child(
            div()
                .flex_1()
                .w_full()
                .min_h_0()
                .rounded_md()
                .bg(crate::ui::theme::studio_field())
                .border_1()
                .border_color(theme.border)
                .overflow_hidden()
                .when_some(app.graph_preview_2d_cache.image(), |el, image| {
                    el.child(img(image).size_full())
                }),
        )
        .child(
            div()
                .w_full()
                .h(px(140.0))
                .flex_shrink_0()
                .rounded_md()
                .bg(crate::ui::theme::studio_field())
                .border_1()
                .border_color(theme.border)
                .overflow_hidden()
                .when_some(app.graph_preview_cross_cache.image(), |el, image| {
                    el.child(img(image).size_full())
                }),
        )
}

fn render_graph_voxel_3d_viewport(
    app: &VoxModStudioApp,
    theme: &gpui_kit::component::Theme,
    fixed_height: Option<f32>,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let base = div()
        .id("graph-voxel-3d-viewport")
        .w_full()
        .rounded_sm()
        .bg(crate::ui::theme::studio_field())
        .border_1()
        .border_color(theme.border)
        .overflow_hidden()
        .cursor_grab();
    let sized = if let Some(height) = fixed_height {
        base.h(px(height)).flex_shrink_0()
    } else {
        base.flex_1().min_h_0()
    };

    sized
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.drag_mode = if event.modifiers.shift {
                    DragMode::PanGraphChunk
                } else {
                    DragMode::OrbitGraphChunk
                };
                this.last_pointer_pos = Some(event.position);
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.drag_mode = DragMode::PanGraphChunk;
                this.last_pointer_pos = Some(event.position);
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.drag_mode = DragMode::PanGraphChunk;
                this.last_pointer_pos = Some(event.position);
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
            if let Some(last) = this.last_pointer_pos {
                let dx = f32::from(event.position.x - last.x);
                let dy = f32::from(event.position.y - last.y);
                match this.drag_mode {
                    DragMode::OrbitGraphChunk => {
                        this.graph_chunk_camera.orbit(dx, dy);
                        this.graph_chunk_render_dirty = true;
                        this.last_pointer_pos = Some(event.position);
                        cx.notify();
                    }
                    DragMode::PanGraphChunk => {
                        this.graph_chunk_camera.pan(dx, dy);
                        this.graph_chunk_render_dirty = true;
                        this.last_pointer_pos = Some(event.position);
                        cx.notify();
                    }
                    _ => {}
                }
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if matches!(
                    this.drag_mode,
                    DragMode::OrbitGraphChunk | DragMode::PanGraphChunk
                ) {
                    this.drag_mode = DragMode::None;
                    this.last_pointer_pos = None;
                    cx.notify();
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Right,
            cx.listener(|this, _, _, cx| {
                if this.drag_mode == DragMode::PanGraphChunk {
                    this.drag_mode = DragMode::None;
                    this.last_pointer_pos = None;
                    cx.notify();
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Middle,
            cx.listener(|this, _, _, cx| {
                if this.drag_mode == DragMode::PanGraphChunk {
                    this.drag_mode = DragMode::None;
                    this.last_pointer_pos = None;
                    cx.notify();
                }
            }),
        )
        .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
            let delta_y = match event.delta {
                ScrollDelta::Lines(d) => d.y,
                ScrollDelta::Pixels(d) => f32::from(d.y) * 0.02,
            };
            this.graph_chunk_camera.zoom(delta_y);
            this.graph_chunk_render_dirty = true;
            cx.notify();
        }))
        .when_some(app.graph_chunk_cache.image(), |el, image| {
            el.child(img(image).size_full())
        })
}

fn render_node_card(
    node: &NoiseGraphNode,
    connections: &[NoiseConnection],
    pan: [f32; 2],
    zoom: f32,
    is_selected: bool,
    pending_pin: Option<PendingGraphPin>,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let node_id = node.id;
    let screen_x = node.position[0] * zoom + pan[0];
    let screen_y = node.position[1] * zoom + pan[1];
    let card_w = NODE_WIDTH * zoom;
    let header_h = NODE_HEADER_HEIGHT * zoom;
    let pin_h = PIN_ROW_HEIGHT * zoom;
    let pin_dot_size = (10.0 * zoom).clamp(6.0, 14.0);
    let header_color = node_header_color(node.kind);
    let input_pins = input_pins_for_kind(node.kind);
    let has_output = node_has_output(node.kind);
    let summary_lines = node_summary_lines(node);

    let mut pins_column = div().flex().flex_col().gap_0p5().py_1();
    let row_count = input_pins.len().max(usize::from(has_output));

    for slot in 0..row_count {
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(pin_h))
            .px_1();

        if let Some((pin_name, pin_type)) = input_pins.get(slot) {
            let connected = connections
                .iter()
                .any(|c| c.to_node == node_id && c.to_slot as usize == slot);
            let is_pending_in = pending_pin
                == Some(PendingGraphPin::Input {
                    node_id,
                    slot: slot as u32,
                });
            let pin_color = pin_type_color(*pin_type);
            let pin_label = if connected {
                format!("{} (ligado)", pin_name)
            } else {
                (*pin_name).to_string()
            };
            row = row.child(
                div()
                    .id(SharedString::from(format!("pin-in-{}-{}", node_id, slot)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .child(
                        div()
                            .w(px(pin_dot_size))
                            .h(px(pin_dot_size))
                            .rounded_full()
                            .bg(if is_pending_in {
                                crate::ui::theme::studio_info()
                            } else if connected {
                                Hsla::from(pin_color)
                            } else {
                                crate::ui::theme::studio_field()
                            })
                            .border_2()
                            .border_color(if is_pending_in {
                                crate::ui::theme::studio_text()
                            } else {
                                Hsla::from(pin_color)
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if is_pending_in {
                                crate::ui::theme::studio_info()
                            } else {
                                crate::ui::theme::studio_text()
                            })
                            .child(pin_label),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.graph_quick_add_menu = None;
                            match this.graph_pending_pin {
                                Some(PendingGraphPin::Output { node_id: from_id }) => {
                                    this.graph_pending_pin = None;
                                    this.connect_graph_nodes(from_id, node_id, slot as u32);
                                    cx.notify();
                                }
                                Some(PendingGraphPin::Input {
                                    node_id: prev_id,
                                    slot: prev_slot,
                                }) if prev_id == node_id && prev_slot == slot as u32 => {
                                    this.graph_pending_pin = None;
                                    cx.notify();
                                }
                                _ => {
                                    if connected {
                                        this.disconnect_graph_slot(node_id, slot as u32);
                                        cx.notify();
                                    } else {
                                        this.graph_pending_pin = Some(PendingGraphPin::Input {
                                            node_id,
                                            slot: slot as u32,
                                        });
                                        cx.notify();
                                    }
                                }
                            }
                        }),
                    ),
            );
        } else {
            row = row.child(div());
        }

        if slot == 0 && has_output {
            let out_color = pin_type_color(output_pin_type(node.kind));
            let is_pending = pending_pin == Some(PendingGraphPin::Output { node_id });
            row = row.child(
                div()
                    .id(SharedString::from(format!("pin-out-{}", node_id)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .child(
                        div()
                            .text_xs()
                            .text_color(if is_pending {
                                crate::ui::theme::studio_info()
                            } else {
                                crate::ui::theme::studio_text()
                            })
                            .child("Out"),
                    )
                    .child(
                        div()
                            .w(px(pin_dot_size))
                            .h(px(pin_dot_size))
                            .rounded_full()
                            .bg(if is_pending { crate::ui::theme::studio_info() } else { Hsla::from(out_color) })
                            .border_2()
                            .border_color(crate::ui::theme::studio_text()),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.graph_quick_add_menu = None;
                            match this.graph_pending_pin {
                                Some(PendingGraphPin::Input {
                                    node_id: to_id,
                                    slot: to_slot,
                                }) => {
                                    this.graph_pending_pin = None;
                                    this.connect_graph_nodes(node_id, to_id, to_slot);
                                    cx.notify();
                                }
                                Some(PendingGraphPin::Output { node_id: prev_id })
                                    if prev_id == node_id =>
                                {
                                    this.graph_pending_pin = None;
                                    cx.notify();
                                }
                                _ => {
                                    this.graph_pending_pin =
                                        Some(PendingGraphPin::Output { node_id });
                                    cx.notify();
                                }
                            }
                        }),
                    ),
            );
        }

        pins_column = pins_column.child(row);
    }

    let mut data_box = div()
        .flex()
        .flex_col()
        .gap_0p5()
        .mx_1()
        .mb_1()
        .px_1p5()
        .py_1()
        .rounded_sm()
        .bg(crate::ui::theme::studio_field())
        .border_1()
        .border_color(crate::ui::theme::studio_border())
        .min_h(px(NODE_DATA_BOX_MIN_HEIGHT * zoom.min(1.2)));

    for line in summary_lines {
        data_box = data_box.child(div().text_xs().text_color(crate::ui::theme::studio_text()).child(line));
    }

    div()
        .id(SharedString::from(format!("graph-node-{}", node_id)))
        .absolute()
        .left(px(screen_x))
        .top(px(screen_y))
        .w(px(card_w))
        .rounded_md()
        .bg(crate::ui::theme::studio_surface())
        .border_2()
        .border_color(if is_selected {
            crate::ui::theme::studio_accent()
        } else {
            crate::ui::theme::studio_border()
        })
        .shadow_md()
        .overflow_hidden()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.graph_quick_add_menu = None;
                this.select_graph_node(node_id, event.modifiers.shift, window, cx);
                this.drag_mode = DragMode::DragGraphNode;
                this.last_pointer_pos = Some(event.position);
                cx.notify();
            }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(header_h))
                .px_2()
                .bg(header_color)
                .child(
                    div()
                        .text_xs()
                        .text_color(crate::ui::theme::studio_text())
                        .child(format!("{} #{}", node_kind_title(node.kind), node.id)),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("del-node-{}", node_id)))
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .text_color(crate::ui::theme::studio_text())
                        .cursor_pointer()
                        .hover(|s| s.bg(crate::ui::theme::studio_danger()))
                        .child("×")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.delete_node_from_selected_graph(node_id, window, cx);
                            }),
                        ),
                ),
        )
        .child(pins_column)
        .child(data_box)
}

fn render_right_panel(
    app: &mut VoxModStudioApp,
    current_graph: Option<&WorldgenGraphAsset>,
    theme: &gpui_kit::component::Theme,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let selected_node = current_graph.and_then(|graph| {
        app.selected_graph_node_id
            .and_then(|id| graph.document.nodes.iter().find(|n| n.id == id))
            .cloned()
    });

    let mut inspector = div().flex().flex_col().gap_2();
    if let Some(node) = selected_node {
        inspector = inspector.child(
            div()
                .text_xs()
                .text_color(crate::ui::theme::studio_info())
                .child(format!("Nó #{} — {}", node.id, node_kind_title(node.kind))),
        );

        match node.kind {
            NoiseNodeKind::Noise2D => {
                inspector = inspector
                    .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Tipo de Ruído"))
                    .child(render_searchable_select(
                        &app.graph_node_noise_type_select,
                        "Tipo de ruído…",
                    ))
                    .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Variante"))
                    .child(render_searchable_select(
                        &app.graph_node_sub_op_select,
                        "Variante...",
                    ))
                    .child(render_number_field(
                        "graph-octaves",
                        "Oitavas",
                        &app.graph_node_octaves_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphOctaves, start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphOctaves, pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-seed-offset",
                        "Seed Offset",
                        &app.graph_node_seed_offset_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphSeedOffset, start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphSeedOffset, pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param0",
                        "Frequência",
                        &app.graph_node_param0_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(0), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(0), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param1",
                        "Lacunaridade",
                        &app.graph_node_param1_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(1), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(1), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param2",
                        "Ganho",
                        &app.graph_node_param2_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(2), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(2), pos, window, cx),
                        cx,
                    ));
            }
            NoiseNodeKind::Constant => {
                inspector = inspector.child(render_number_field(
                        "graph-param0",
                        "Valor Constante",
                        &app.graph_node_param0_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(0), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(0), pos, window, cx),
                        cx,
                    ));
            }
            NoiseNodeKind::ContextInput => {
                inspector = inspector
                    .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Fonte de Contexto"))
                    .child(render_searchable_select(
                        &app.graph_node_sub_op_select,
                        "Fonte...",
                    ));
            }
            NoiseNodeKind::MathUnary | NoiseNodeKind::MathBinary => {
                inspector = inspector
                    .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Operação"))
                    .child(render_searchable_select(
                        &app.graph_node_sub_op_select,
                        "Operação…",
                    ));
            }
            NoiseNodeKind::Remap => {
                inspector = inspector
                    .child(render_number_field(
                        "graph-param0",
                        "In Min",
                        &app.graph_node_param0_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(0), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(0), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param1",
                        "In Max",
                        &app.graph_node_param1_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(1), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(1), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param2",
                        "Out Min",
                        &app.graph_node_param2_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(2), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(2), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param3",
                        "Out Max",
                        &app.graph_node_param3_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(3), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(3), pos, window, cx),
                        cx,
                    ));
            }
            NoiseNodeKind::Interpolate => {
                inspector = inspector.child(render_number_field(
                        "graph-param0",
                        "Alpha Padrão",
                        &app.graph_node_param0_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(0), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(0), pos, window, cx),
                        cx,
                    ));
            }
            NoiseNodeKind::ThresholdGate => {
                inspector = inspector
                    .child(render_number_field(
                        "graph-param0",
                        "Threshold",
                        &app.graph_node_param0_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(0), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(0), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param1",
                        "Suavização",
                        &app.graph_node_param1_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(1), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(1), pos, window, cx),
                        cx,
                    ));
            }
            NoiseNodeKind::SmoothSelect => {
                inspector = inspector
                    .child(render_number_field(
                        "graph-param0",
                        "Threshold",
                        &app.graph_node_param0_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(0), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(0), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param1",
                        "Falloff",
                        &app.graph_node_param1_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(1), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(1), pos, window, cx),
                        cx,
                    ));
            }
            NoiseNodeKind::Clamp => {
                inspector = inspector
                    .child(render_number_field(
                        "graph-param0",
                        "Min",
                        &app.graph_node_param0_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(0), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(0), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param1",
                        "Max",
                        &app.graph_node_param1_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(1), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(1), pos, window, cx),
                        cx,
                    ));
            }
            NoiseNodeKind::Terrace => {
                inspector = inspector
                    .child(render_number_field(
                        "graph-param0",
                        "Steps",
                        &app.graph_node_param0_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(0), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(0), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param1",
                        "Smoothness",
                        &app.graph_node_param1_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(1), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(1), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param2",
                        "Min",
                        &app.graph_node_param2_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(2), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(2), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param3",
                        "Max",
                        &app.graph_node_param3_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(3), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(3), pos, window, cx),
                        cx,
                    ));
            }
            NoiseNodeKind::DomainWarp => {
                inspector = inspector
                    .child(render_number_field(
                        "graph-seed-offset",
                        "Seed Offset",
                        &app.graph_node_seed_offset_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphSeedOffset, start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphSeedOffset, pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param0",
                        "Frequência Warp",
                        &app.graph_node_param0_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(0), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(0), pos, window, cx),
                        cx,
                    ))
                    .child(render_number_field(
                        "graph-param1",
                        "Amplitude Warp",
                        &app.graph_node_param1_slider,
                        |this, start_x, _, _| this.start_number_field_scrub(NumberFieldTarget::GraphParam(1), start_x),
                        |this, pos, window, cx| this.open_number_field_config(NumberFieldTarget::GraphParam(1), pos, window, cx),
                        cx,
                    ));
            }
            NoiseNodeKind::SubGraph => {
                inspector = inspector
                    .child(div().text_xs().text_color(crate::ui::theme::studio_muted()).child("Subgrafo Alvo"))
                    .child(render_searchable_select(
                        &app.graph_node_subgraph_select,
                        "Selecionar subgrafo...",
                    ));
            }
            NoiseNodeKind::Noise3D => {
                inspector = inspector.child(
                    div()
                        .text_xs()
                        .text_color(crate::ui::theme::studio_muted())
                        .child("Noise 3D (edição completa em UGW-16)."),
                );
            }
            NoiseNodeKind::DomainWarp3D => {
                inspector = inspector.child(
                    div()
                        .text_xs()
                        .text_color(crate::ui::theme::studio_muted())
                        .child("Domain Warp 3D (edição completa em UGW-16)."),
                );
            }
            NoiseNodeKind::Output => {
                inspector = inspector.child(
                    div()
                        .text_xs()
                        .text_color(crate::ui::theme::studio_muted())
                        .child("Saída final do grafo (conecte o valor de entrada)."),
                );
            }
        }
    } else {
        inspector = inspector.child(
            div()
                .text_xs()
                .text_color(crate::ui::theme::studio_muted())
                .child("Clique em um nó no canvas para editar seus parâmetros."),
        );
    }

    let stats_text = match app.last_graph_preview_stats {
        Some((min_v, max_v, mean_v)) => {
            format!("Mín: {:.3} | Máx: {:.3} | Média: {:.3}", min_v, max_v, mean_v)
        }
        None => "Sem preview compilado".to_string(),
    };

    let mut content = div()
        .flex()
        .flex_col()
        .gap_3()
        .w_full()
        .child(div().flex_shrink_0().child(Label::new("Inspetor de Nó").text_sm()))
        .child(div().flex_shrink_0().w_full().child(inspector))
        .child(div().flex_shrink_0().w_full().h(px(1.0)).bg(theme.border))
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .child(Label::new("Visualização do Resultado").text_sm()),
        )
        .child(
            div()
                .flex_shrink_0()
                .w_full()
                .child(render_searchable_select(
                    &app.graph_preview_mode_select,
                    "Modo de preview...",
                )),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(crate::ui::theme::studio_muted())
                .child(stats_text),
        );

    if app.graph_center_view != GraphCenterView::NodeEditor {
        let node_count = current_graph.map(|g| g.document.nodes.len()).unwrap_or(0);
        let conn_count = current_graph
            .map(|g| g.document.connections.len())
            .unwrap_or(0);
        content = content.child(
            div()
                .flex_shrink_0()
                .w_full()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_sm()
                .bg(crate::ui::theme::studio_surface())
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(crate::ui::theme::studio_info())
                                .child("Editor de Nós"),
                        )
                        .child(
                            Button::new("graph-swap-nodes-center")
                                .label("⇄ Trocar")
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_graph_center_view(GraphCenterView::NodeEditor, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(crate::ui::theme::studio_muted())
                        .child(format!("{} nós · {} conexões", node_count, conn_count)),
                ),
        );
    }

    if app.graph_center_view != GraphCenterView::Voxel3D {
        content = content
            .child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(crate::ui::theme::studio_info())
                            .child("Preview 3D Voxel (128x128)"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("graph-reset-cam")
                                    .label("Reset câmera")
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.graph_chunk_camera =
                                            OrbitCamera::for_biome_chunk_128();
                                        this.graph_chunk_render_dirty = true;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("graph-swap-3d-center")
                                    .label("⇄ Trocar")
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_graph_center_view(GraphCenterView::Voxel3D, cx);
                                    })),
                            ),
                    ),
            )
            .child(render_graph_voxel_3d_viewport(app, theme, Some(230.0), cx));
    }

    if app.graph_center_view != GraphCenterView::Map2D {
        content = content
            .child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(crate::ui::theme::studio_info())
                            .child("Mapa 2D & Corte"),
                    )
                    .child(
                        Button::new("graph-swap-2d-center")
                            .label("⇄ Trocar")
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_graph_center_view(GraphCenterView::Map2D, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .h(px(185.0))
                    .rounded_sm()
                    .bg(crate::ui::theme::studio_field())
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .when_some(app.graph_preview_2d_cache.image(), |el, image| {
                        el.child(img(image).size_full())
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(crate::ui::theme::studio_muted())
                    .child("Corte Transversal 1D"),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .h(px(84.0))
                    .rounded_sm()
                    .bg(crate::ui::theme::studio_field())
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .when_some(app.graph_preview_cross_cache.image(), |el, image| {
                        el.child(img(image).size_full())
                    }),
            );
    }

    div()
        .id("graph-right-panel-scroll")
        .w(px(360.0))
        .h_full()
        .p_2()
        .rounded_md()
        .bg(theme.secondary)
        .border_1()
        .border_color(theme.border)
        .overflow_y_scroll()
        .child(content)
}

fn paint_canvas_grid(bounds: Bounds<Pixels>, pan: [f32; 2], zoom: f32, window: &mut Window) {
    let minor_step = (24.0 * zoom).max(10.0);
    let major_step = (120.0 * zoom).max(50.0);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);

    let draw_lines = |step: f32, color: Rgba, thickness: f32, window: &mut Window| {
        let start_x = pan[0].rem_euclid(step);
        let mut x = start_x;
        while x < width {
            let mut builder = PathBuilder::stroke(px(thickness));
            builder.move_to(point(bounds.origin.x + px(x), bounds.origin.y));
            builder.line_to(point(bounds.origin.x + px(x), bounds.origin.y + px(height)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
            x += step;
        }

        let start_y = pan[1].rem_euclid(step);
        let mut y = start_y;
        while y < height {
            let mut builder = PathBuilder::stroke(px(thickness));
            builder.move_to(point(bounds.origin.x, bounds.origin.y + px(y)));
            builder.line_to(point(bounds.origin.x + px(width), bounds.origin.y + px(y)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
            y += step;
        }
    };

    draw_lines(minor_step, crate::ui::theme::studio_grid_minor().into(), 1.0, window);
    draw_lines(major_step, crate::ui::theme::studio_grid_major().into(), 1.3, window);
}

fn paint_bezier_wire(
    start: Point<Pixels>,
    end: Point<Pixels>,
    color: Rgba,
    thickness: f32,
    window: &mut Window,
) {
    let sx = f32::from(start.x);
    let sy = f32::from(start.y);
    let ex = f32::from(end.x);
    let ey = f32::from(end.y);
    let dx = (ex - sx).abs().max(48.0) * 0.5;
    let c1x = sx + dx;
    let c1y = sy;
    let c2x = ex - dx;
    let c2y = ey;

    let mut builder = PathBuilder::stroke(px(thickness));
    builder.move_to(start);
    for i in 1..=BEZIER_SEGMENTS {
        let t = i as f32 / BEZIER_SEGMENTS as f32;
        let inv = 1.0 - t;
        let px_x = inv * inv * inv * sx
            + 3.0 * inv * inv * t * c1x
            + 3.0 * inv * t * t * c2x
            + t * t * t * ex;
        let px_y = inv * inv * inv * sy
            + 3.0 * inv * inv * t * c1y
            + 3.0 * inv * t * t * c2y
            + t * t * t * ey;
        builder.line_to(point(px(px_x), px(px_y)));
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn output_pin_screen_pos(node: &NoiseGraphNode, pan: [f32; 2], zoom: f32) -> [f32; 2] {
    [
        (node.position[0] + NODE_WIDTH) * zoom + pan[0],
        (node.position[1] + NODE_HEADER_HEIGHT + 4.0 + PIN_ROW_HEIGHT * 0.5) * zoom + pan[1],
    ]
}

fn input_pin_screen_pos(
    node: &NoiseGraphNode,
    slot: usize,
    pan: [f32; 2],
    zoom: f32,
) -> [f32; 2] {
    [
        node.position[0] * zoom + pan[0],
        (node.position[1]
            + NODE_HEADER_HEIGHT
            + 4.0
            + PIN_ROW_HEIGHT * (slot as f32 + 0.5))
            * zoom
            + pan[1],
    ]
}

fn node_summary_lines(node: &NoiseGraphNode) -> Vec<String> {
    match node.kind {
        NoiseNodeKind::Noise2D => {
            let noise_name = match node.noise_type {
                0 => "Simplex",
                1 => "Perlin",
                2 => "Value",
                _ => "Cellular",
            };
            let variant_name = match node.sub_op {
                0 => "Single",
                1 => "FBM",
                2 => "Ridged",
                _ => "Billow",
            };
            vec![
                format!("{} · {}", noise_name, variant_name),
                format!("Freq {:.4} · Oct {}", node.param0, node.octaves),
                format!("Lac {:.2} · Gain {:.2} · Seed {}", node.param1, node.param2, node.seed_offset),
            ]
        }
        NoiseNodeKind::Constant => vec![format!("Valor: {:.4}", node.param0)],
        NoiseNodeKind::ContextInput => {
            let source_name = match node.sub_op {
                0 => "Raw X",
                1 => "Raw Z",
                2 => "Warped X",
                3 => "Warped Z",
                4 => "Base Height",
                5 => "Eroded Height",
                6 => "Temperature",
                7 => "Humidity",
                8 => "World Y",
                9 => "Depth",
                10 => "Column Height",
                _ => "Humidity",
            };
            vec![format!("Fonte: {}", source_name)]
        }
        NoiseNodeKind::MathUnary => {
            let op_name = match node.sub_op {
                0 => "Abs",
                1 => "Neg",
                2 => "Sqrt",
                3 => "Square",
                4 => "Sin",
                5 => "Cos",
                6 => "Floor",
                7 => "Fract",
                8 => "OneMinus",
                _ => "Smoothstep01",
            };
            vec![format!("Op: {}", op_name)]
        }
        NoiseNodeKind::MathBinary => {
            let op_name = match node.sub_op {
                0 => "Add",
                1 => "Sub",
                2 => "Mul",
                3 => "Div",
                4 => "Min",
                5 => "Max",
                6 => "Pow",
                _ => "Step",
            };
            vec![format!("Op: {}", op_name)]
        }
        NoiseNodeKind::Remap => vec![
            format!("In: [{:.2}, {:.2}]", node.param0, node.param1),
            format!("Out: [{:.2}, {:.2}]", node.param2, node.param3),
        ],
        NoiseNodeKind::Interpolate => vec![format!("Alpha padrão: {:.2}", node.param0)],
        NoiseNodeKind::ThresholdGate => vec![
            format!("Threshold: {:.2}", node.param0),
            format!("Suavização: {:.2}", node.param1),
        ],
        NoiseNodeKind::SmoothSelect => vec![
            format!("Threshold: {:.2}", node.param0),
            format!("Falloff: {:.2}", node.param1),
        ],
        NoiseNodeKind::Clamp => vec![format!("Faixa: [{:.2}, {:.2}]", node.param0, node.param1)],
        NoiseNodeKind::Terrace => vec![
            format!("Steps: {:.0} · Smooth: {:.2}", node.param0.max(1.0), node.param1),
            format!("Faixa: [{:.2}, {:.2}]", node.param2, node.param3),
        ],
        NoiseNodeKind::DomainWarp => vec![
            format!("Warp Freq: {:.4}", node.param0),
            format!("Warp Amp: {:.2} · Seed {}", node.param1, node.seed_offset),
        ],
        NoiseNodeKind::SubGraph => vec![format!(
            "Target: {}",
            node.subgraph_id.as_deref().unwrap_or("(nenhum)")
        )],
        NoiseNodeKind::Noise3D => vec![
            format!("Freq {:.4} · Oct {}", node.param0, node.octaves),
            format!("Estir. Y {:.2} · Seed {}", node.param3, node.seed_offset),
        ],
        NoiseNodeKind::DomainWarp3D => vec![
            format!("Warp3D Freq: {:.4}", node.param0),
            format!("Amp: {:.2} · Eixo {}", node.param1, node.extra0),
        ],
        NoiseNodeKind::Output => vec!["Saída final do grafo".to_string()],
    }
}

fn node_kind_title(kind: NoiseNodeKind) -> &'static str {
    match kind {
        NoiseNodeKind::Constant => "Constante",
        NoiseNodeKind::ContextInput => "Contexto",
        NoiseNodeKind::Noise2D => "Noise 2D",
        NoiseNodeKind::Noise3D => "Noise 3D",
        NoiseNodeKind::DomainWarp3D => "Domain Warp 3D",
        NoiseNodeKind::MathUnary => "Math Unary",
        NoiseNodeKind::MathBinary => "Math Binary",
        NoiseNodeKind::Interpolate => "Interpolate",
        NoiseNodeKind::Remap => "Remap",
        NoiseNodeKind::ThresholdGate => "Threshold Gate",
        NoiseNodeKind::SmoothSelect => "Smooth Select",
        NoiseNodeKind::Clamp => "Clamp",
        NoiseNodeKind::Terrace => "Terrace",
        NoiseNodeKind::DomainWarp => "Domain Warp",
        NoiseNodeKind::SubGraph => "Subgrafo",
        NoiseNodeKind::Output => "Output",
    }
}

fn node_header_color(kind: NoiseNodeKind) -> Rgba {
    crate::ui::theme::graph_node_accent(kind).into()
}

fn paint_selection_box(
    bounds: Bounds<Pixels>,
    start: [f32; 2],
    end: [f32; 2],
    window: &mut Window,
) {
    let min_x = start[0].min(end[0]);
    let max_x = start[0].max(end[0]);
    let min_y = start[1].min(end[1]);
    let max_y = start[1].max(end[1]);
    let width = (max_x - min_x).max(1.0);
    let height = (max_y - min_y).max(1.0);
    let rect = Bounds::new(
        point(bounds.origin.x + px(min_x), bounds.origin.y + px(min_y)),
        size(px(width), px(height)),
    );
    window.paint_quad(gpui::fill(rect, crate::ui::theme::studio_selection_box_fill()));

    let mut border = PathBuilder::stroke(px(1.5));
    border.move_to(point(bounds.origin.x + px(min_x), bounds.origin.y + px(min_y)));
    border.line_to(point(bounds.origin.x + px(max_x), bounds.origin.y + px(min_y)));
    border.line_to(point(bounds.origin.x + px(max_x), bounds.origin.y + px(max_y)));
    border.line_to(point(bounds.origin.x + px(min_x), bounds.origin.y + px(max_y)));
    border.line_to(point(bounds.origin.x + px(min_x), bounds.origin.y + px(min_y)));
    if let Ok(path) = border.build() {
        window.paint_path(path, crate::ui::theme::studio_accent());
    }
}

fn estimate_node_height(kind: NoiseNodeKind) -> f32 {
    let pin_rows = input_pins_for_kind(kind)
        .len()
        .max(usize::from(node_has_output(kind)));
    NODE_HEADER_HEIGHT + 8.0 + (pin_rows as f32) * PIN_ROW_HEIGHT + NODE_DATA_BOX_MIN_HEIGHT + 12.0
}

fn output_pin_type(kind: NoiseNodeKind) -> PinDataType {
    match kind {
        NoiseNodeKind::DomainWarp => PinDataType::Vec2,
        NoiseNodeKind::Interpolate
        | NoiseNodeKind::ThresholdGate
        | NoiseNodeKind::SmoothSelect => PinDataType::Mask,
        _ => PinDataType::Float,
    }
}

fn pin_type_color(pin_type: PinDataType) -> Rgba {
    match pin_type {
        PinDataType::Float => crate::ui::theme::studio_info().into(),
        PinDataType::Vec2 => crate::ui::theme::studio_accent().into(),
        PinDataType::Mask => crate::ui::theme::studio_ok().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn copy_paste_group_preserves_internal_connections_and_offsets_positions() {
        let mut doc = create_template_graph_document("mod", "terrain", "terrain");
        let mut selected = BTreeSet::new();
        selected.insert(1);
        selected.insert(2);

        let clipboard = copy_nodes_to_clipboard(&doc, &selected).expect("clipboard");
        assert_eq!(clipboard.nodes.len(), 2);
        assert_eq!(clipboard.connections.len(), 1);
        assert_eq!(clipboard.connections[0].from_node, 1);
        assert_eq!(clipboard.connections[0].to_node, 2);

        let pasted_ids = paste_clipboard_into_document(&mut doc, &clipboard, [40.0, 40.0]);
        assert_eq!(pasted_ids.len(), 2);
        assert_eq!(doc.nodes.len(), 5);
        assert_eq!(doc.connections.len(), 3);

        let new_n1 = doc.nodes.iter().find(|n| n.id == pasted_ids[0]).unwrap();
        let new_n2 = doc.nodes.iter().find(|n| n.id == pasted_ids[1]).unwrap();
        assert!((new_n1.position[0] - 120.0).abs() < 1e-3);
        assert!((new_n1.position[1] - 140.0).abs() < 1e-3);
        assert!((new_n2.position[0] - 380.0).abs() < 1e-3);
        assert!((new_n2.position[1] - 140.0).abs() < 1e-3);
        assert!(doc.connections.iter().any(|c| {
            c.from_node == pasted_ids[0] && c.to_node == pasted_ids[1] && c.to_slot == 0
        }));
    }

    #[core::prelude::v1::test]
    fn delete_group_leaves_no_orphan_connections() {
        let mut doc = create_template_graph_document("mod", "erosion", "erosion");
        let mut to_delete = BTreeSet::new();
        to_delete.insert(2);
        to_delete.insert(4);

        delete_nodes_from_document(&mut doc, &to_delete);
        assert_eq!(doc.nodes.len(), 3);
        assert!(doc.nodes.iter().all(|n| !to_delete.contains(&n.id)));
        assert!(doc.connections.iter().all(|c| {
            !to_delete.contains(&c.from_node) && !to_delete.contains(&c.to_node)
        }));
        assert!(doc.connections.is_empty());
    }

    #[core::prelude::v1::test]
    fn box_select_finds_intersecting_nodes_regardless_of_drag_direction() {
        let doc = create_template_graph_document("mod", "terrain", "terrain");
        let selected = nodes_in_selection_box(&doc, [400.0, 220.0], [50.0, 80.0]);
        assert!(selected.contains(&1));
        assert!(selected.contains(&2));
        assert!(!selected.contains(&3));
    }

    #[core::prelude::v1::test]
    fn quick_add_filter_respects_pending_pin_direction() {
        let from_output = filtered_quick_add_node_kinds(
            Some(PendingGraphPin::Output { node_id: 1 }),
            "",
        );
        assert!(from_output.iter().all(|(_, kind, _)| !input_pins_for_kind(*kind).is_empty()));
        assert!(!from_output.iter().any(|(_, kind, _)| *kind == NoiseNodeKind::Noise2D));

        let from_input = filtered_quick_add_node_kinds(
            Some(PendingGraphPin::Input { node_id: 3, slot: 0 }),
            "",
        );
        assert!(from_input.iter().all(|(_, kind, _)| node_has_output(*kind)));
        assert!(!from_input.iter().any(|(_, kind, _)| *kind == NoiseNodeKind::Output));
    }
}
