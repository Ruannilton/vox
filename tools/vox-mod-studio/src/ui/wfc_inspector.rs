use std::collections::BTreeSet;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::*;
use vox_vpack::{WfcPiece, WfcTerrain};

use crate::ui::app_shell::{ListCollectionKind, ListContextMenu, VoxModStudioApp};
use crate::ui::app_shell_wfc::{WfcField, WfcStatus};
use crate::ui::controls::{
    ListPanelRow, render_error_text, render_inspector_section, render_list_panel,
    render_searchable_select, render_segmented,
};
use crate::ui::theme::{
    CONTROL_HEIGHT, SPACE_1, SPACE_2, SPACE_3, TOOLBAR_HEIGHT, studio_border, studio_danger,
    studio_muted, studio_surface,
};
use crate::wfc_structure::{WfcStructureAsset, connection_warnings};

const PIECE_LIST_HEIGHT: f32 = 240.0;
const TERRAIN_OPTIONS: [(&str, &str); 3] = [
    ("free", "Livre"),
    ("buried", "Enterrada"),
    ("surface", "Superfície"),
];
const TERRAIN_VALUES: [WfcTerrain; 3] = [WfcTerrain::Free, WfcTerrain::Buried, WfcTerrain::Surface];
const FACE_LABELS: [&str; 6] = [
    "Leste (+X)",
    "Oeste (−X)",
    "Cima (+Y)",
    "Baixo (−Y)",
    "Sul (+Z)",
    "Norte (−Z)",
];

pub(crate) fn render_wfc_inspector(
    app: &mut VoxModStudioApp,
    area: &WfcStructureAsset,
    mono: SharedString,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let extents = area.rules.extents();
    div()
        .flex()
        .flex_col()
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .p(px(SPACE_3))
                .gap(px(SPACE_2))
                .child(render_labeled(
                    "Nome",
                    Input::new(&app.structure_name_input),
                ))
                .child(render_help(format!(
                    "Área de {} × {} × {} voxels",
                    extents[0], extents[1], extents[2]
                ))),
        )
        .child(render_pieces_section(app, area, cx))
        .child(render_selected_piece_section(app, area, mono.clone(), cx))
        .child(render_area_section(app, area, mono.clone(), cx))
        .child(crate::ui::structures_tab::render_terrain_adaptation_section(
            app,
            mono.clone(),
            false,
            true,
            cx,
        ))
        .child(render_border_section(app, cx))
        .child(render_rules_section(app, mono, cx))
        .child(crate::ui::audio_sections::render_structure_audio_section(app, cx))
}

pub(crate) fn render_wfc_transport_bar(
    app: &VoxModStudioApp,
    mono: SharedString,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let (status_text, status_color) = match &app.wfc_editor.status {
        WfcStatus::Idle => (String::new(), studio_muted()),
        WfcStatus::Working(text) | WfcStatus::Ready(text) => (text.clone(), studio_muted()),
        WfcStatus::Failed(text) => (text.clone(), studio_danger()),
    };
    let can_save = app.can_save_wfc_result();
    div()
        .flex()
        .flex_row()
        .items_center()
        .h(px(TOOLBAR_HEIGHT))
        .flex_none()
        .px(px(SPACE_2))
        .gap(px(SPACE_2))
        .bg(studio_surface())
        .border_t_1()
        .border_color(studio_border())
        .overflow_hidden()
        .child(div().text_xs().text_color(studio_muted()).child("Seed"))
        .child(
            div()
                .w(px(104.0))
                .flex_none()
                .font_family(mono)
                .child(Input::new(app.wfc_editor.input(WfcField::Seed))),
        )
        .child(
            Button::new("wfc-next-seed")
                .label("Outra seed")
                .h(px(CONTROL_HEIGHT))
                .on_click(cx.listener(|this, _, window, cx| {
                    let next_seed = this
                        .sim_seed
                        .wrapping_mul(1_664_525)
                        .wrapping_add(1_013_904_223);
                    this.set_wfc_seed(next_seed, window, cx);
                })),
        )
        .child(
            Button::new("wfc-test-seeds")
                .label("Testar 20 seeds")
                .tooltip("Conta em quantas seeds as peças se encaixam")
                .h(px(CONTROL_HEIGHT))
                .on_click(cx.listener(|this, _, _, cx| this.test_wfc_seeds(cx))),
        )
        .child(
            div()
                .id("wfc-status")
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(status_color)
                .child(status_text),
        )
        .child(
            Button::new("wfc-save-static")
                .label("Salvar como estática")
                .tooltip(if can_save {
                    "Cria uma estrutura estática com este resultado"
                } else {
                    "Disponível para resultados de até 32 × 64 × 32 voxels"
                })
                .h(px(CONTROL_HEIGHT))
                .disabled(!can_save)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.save_wfc_result_as_static(window, cx);
                })),
        )
}

fn render_pieces_section(
    app: &VoxModStudioApp,
    area: &WfcStructureAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let filter_input = app.wfc_editor.input(WfcField::PieceFilter);
    let filter = filter_input.read(cx).value().to_lowercase();
    let rows = area
        .rules
        .pieces
        .iter()
        .enumerate()
        .map(|(index, piece)| (index, piece, piece_label(piece)))
        .filter(|(_, _, label)| label.to_lowercase().contains(&filter))
        .map(|(index, piece, label)| ListPanelRow {
            index,
            label,
            badge: Some(format!("×{}", piece.weight)),
            thumbnail: None,
            swatch: None,
            selected: index == app.wfc_editor.selected_piece,
        })
        .collect();
    div()
        .h(px(PIECE_LIST_HEIGHT))
        .w_full()
        .flex_none()
        .border_t_1()
        .border_color(studio_border())
        .child(render_list_panel(
            "wfc-pieces",
            "Peças",
            area.rules.pieces.len(),
            "Nova peça",
            filter_input,
            "Nenhuma peça corresponde.",
            rows,
            !filter.is_empty(),
            |this: &mut VoxModStudioApp, window, cx| this.add_wfc_piece(window, cx),
            |this, index, window, cx| this.select_wfc_piece(index, window, cx),
            |this, index, pos, _, cx| {
                this.active_popover = None;
                this.list_context_menu = Some(ListContextMenu {
                    kind: ListCollectionKind::WfcPieces,
                    index,
                    pos,
                });
                cx.notify();
            },
            cx,
        ))
}

fn render_selected_piece_section(
    app: &VoxModStudioApp,
    area: &WfcStructureAsset,
    mono: SharedString,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let editor = &app.wfc_editor;
    let mut content = div().flex().flex_col().gap(px(SPACE_2));
    if let Some(piece) = area.rules.pieces.get(editor.selected_piece) {
        let can_rotate = area.rules.piece_size[0] == area.rules.piece_size[2];
        content = content
            .child(render_labeled(
                "Estrutura estática",
                render_searchable_select(&editor.piece_select, "Selecione uma estrutura"),
            ))
            .child(render_help(
                "Encaixes: lados com o mesmo rótulo se conectam.",
            ))
            .child(render_face_grid(app, WfcField::PieceFace))
            .child(
                Checkbox::new("wfc-piece-rotation")
                    .label("Permitir girar a peça")
                    .checked(piece.allow_rotation)
                    .disabled(!can_rotate && !piece.allow_rotation)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        let allow_rotation = *checked;
                        this.edit_selected_wfc_piece(cx, |piece| {
                            piece.allow_rotation = allow_rotation;
                        });
                    })),
            )
            .child(render_field_row(
                app,
                &[
                    ("Peso", WfcField::PieceWeight),
                    ("Andares", WfcField::PieceLayers),
                ],
                mono.clone(),
            ))
            .child(render_field_row(
                app,
                &[
                    ("Mínimo", WfcField::PieceMinimum),
                    ("Máximo", WfcField::PieceMaximum),
                ],
                mono,
            ))
            .child(render_help(
                "Peso maior aparece mais. Andares a partir de 0: “0” ou “0-2”.",
            ))
            .child(render_labeled(
                "Terreno",
                render_segmented(
                    "wfc-piece-terrain",
                    &TERRAIN_OPTIONS,
                    TERRAIN_VALUES
                        .iter()
                        .position(|&terrain| terrain == piece.terrain)
                        .unwrap_or(0),
                    |this: &mut VoxModStudioApp, index, _, cx| {
                        this.edit_selected_wfc_piece(cx, |piece| {
                            piece.terrain = TERRAIN_VALUES[index];
                        });
                    },
                    cx,
                ),
            ))
            .child(render_help(
                "Enterrada fica abaixo do chão. Superfície fica com o piso no nível do chão.",
            ));
    } else {
        content = content.child(render_help("Adicione uma peça com o botão +."));
    }
    for warning in connection_warnings(&area.rules) {
        content = content.child(render_error_text(&format!("Erro: {warning}")));
    }
    render_inspector_section(
        "wfc-piece",
        "Peça selecionada",
        app.is_section_collapsed("wfc-piece"),
        |this: &mut VoxModStudioApp, _, cx| this.toggle_section("wfc-piece", cx),
        content,
        cx,
    )
}

fn render_area_section(
    app: &VoxModStudioApp,
    area: &WfcStructureAsset,
    mono: SharedString,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let axis_row = |title: &'static str, field: fn(usize) -> WfcField| {
        render_labeled(
            title,
            render_field_row(
                app,
                &[("X", field(0)), ("Y", field(1)), ("Z", field(2))],
                mono.clone(),
            ),
        )
    };
    let content = div()
        .flex()
        .flex_col()
        .gap(px(SPACE_2))
        .child(axis_row("Tamanho da peça (voxels)", WfcField::PieceSize))
        .child(axis_row("Grade (peças)", WfcField::Grid))
        .child(axis_row("Âncora (anchor_offset)", WfcField::Anchor))
        .child(
            Button::new("wfc-center-anchor")
                .label("Centralizar âncora")
                .h(px(CONTROL_HEIGHT))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.edit_selected_wfc_structure(cx, WfcStructureAsset::center_anchor);
                    this.sync_wfc_inputs(window, cx);
                })),
        )
        .child(
            Checkbox::new("wfc-random-yaw")
                .label("Rotação aleatória (random_yaw)")
                .checked(area.random_yaw)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    let random_yaw = *checked;
                    this.edit_selected_wfc_structure(cx, |area| area.random_yaw = random_yaw);
                })),
        )
        .child(
            Checkbox::new("wfc-carve-air")
                .label("Escavar o terreno dentro das peças")
                .checked(area.rules.carve_air)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    let carve_air = *checked;
                    this.edit_selected_wfc_structure(cx, |area| area.rules.carve_air = carve_air);
                })),
        );
    render_inspector_section(
        "wfc-area",
        "Área e âncora",
        app.is_section_collapsed("wfc-area"),
        |this: &mut VoxModStudioApp, _, cx| this.toggle_section("wfc-area", cx),
        content,
        cx,
    )
}

fn render_border_section(
    app: &VoxModStudioApp,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let content = div()
        .flex()
        .flex_col()
        .gap(px(SPACE_2))
        .child(render_help(
            "Rótulos aceitos na borda da área, separados por vírgula. Vazio aceita qualquer um.",
        ))
        .child(render_face_grid(app, WfcField::Border));
    render_inspector_section(
        "wfc-border",
        "Borda da área",
        app.is_section_collapsed("wfc-border"),
        |this: &mut VoxModStudioApp, _, cx| this.toggle_section("wfc-border", cx),
        content,
        cx,
    )
}

fn render_rules_section(
    app: &VoxModStudioApp,
    mono: SharedString,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let editor = &app.wfc_editor;
    let content = div()
        .flex()
        .flex_col()
        .gap(px(SPACE_2))
        .child(render_labeled(
            "Rótulos de passagem",
            Input::new(editor.input(WfcField::Passages)),
        ))
        .child(render_help(
            "Partes sem passagem até a área principal são descartadas.",
        ))
        .child(render_labeled(
            "Rótulos que exigem a mesma rotação",
            Input::new(editor.input(WfcField::Oriented)),
        ))
        .child(render_help(
            "Para encaixes entre andares, como as duas metades de uma escada.",
        ))
        .child(render_field_row(
            app,
            &[("Tentativas", WfcField::Attempts)],
            mono,
        ));
    render_inspector_section(
        "wfc-rules",
        "Regras",
        app.is_section_collapsed("wfc-rules"),
        |this: &mut VoxModStudioApp, _, cx| this.toggle_section("wfc-rules", cx),
        content,
        cx,
    )
}

fn piece_label(piece: &WfcPiece) -> String {
    if piece.structure.is_some() {
        return piece.display_name().to_string();
    }
    let labels: BTreeSet<&str> = piece
        .faces
        .as_array()
        .into_iter()
        .map(String::as_str)
        .collect();
    let labels: Vec<&str> = labels.into_iter().collect();
    format!("{} ({})", piece.display_name(), labels.join(", "))
}

fn render_face_grid(app: &VoxModStudioApp, field: fn(usize) -> WfcField) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(SPACE_2))
        .children(FACE_LABELS.chunks(2).enumerate().map(|(row, labels)| {
            div()
                .flex()
                .flex_row()
                .gap(px(SPACE_2))
                .children(labels.iter().enumerate().map(|(column, label)| {
                    div().flex_1().min_w_0().child(render_labeled(
                        label,
                        Input::new(app.wfc_editor.input(field(row * 2 + column))),
                    ))
                }))
        }))
}

fn render_field_row(
    app: &VoxModStudioApp,
    fields: &[(&'static str, WfcField)],
    mono: SharedString,
) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(px(SPACE_2))
        .children(fields.iter().map(|&(label, field)| {
            div().flex_1().min_w_0().child(render_labeled(
                label,
                div()
                    .font_family(mono.clone())
                    .child(Input::new(app.wfc_editor.input(field))),
            ))
        }))
}

pub(crate) fn render_labeled(label: &str, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(SPACE_1))
        .child(
            div()
                .text_xs()
                .text_color(studio_muted())
                .child(label.to_string()),
        )
        .child(control)
}

pub(crate) fn render_help(text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(studio_muted())
        .child(text.into())
}
