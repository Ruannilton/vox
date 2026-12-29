use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::item_folders::FolderCollection;
use crate::ore_model::{ORE_AIR_MODES, ORE_DISTRIBUTIONS, ORE_VEIN_SHAPES};
use crate::presets::OrePresetKind;
use crate::ui::app_shell::VoxModStudioApp;
use crate::ui::controls::{
    render_bottom_dock, render_inspector_section, render_segmented, render_vertical_resize_handle,
    render_workspace_toolbar,
};
use crate::ui::theme::{
    CONTROL_HEIGHT, SPACE_1, SPACE_2, SPACE_3, SPACE_4, studio_accent, studio_border,
    studio_danger, studio_field, studio_muted, studio_raised, studio_selection_bg, studio_surface,
    studio_text,
};

pub fn render_ores_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    app.refresh_ore_preview(window);

    let filter = app
        .ore_editor
        .filter_input
        .read(cx)
        .value()
        .to_lowercase();
    let visible_indices: Vec<usize> = app
        .project
        .ores
        .iter()
        .enumerate()
        .filter(|(_, ore)| filter.is_empty() || ore.name().to_lowercase().contains(&filter))
        .map(|(index, _)| index)
        .collect();
    let selected_index = app.ore_editor.selected;
    let selected_ore = app.project.ores.get(selected_index).cloned();
    let ore_count = app.project.ores.len();
    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let dock_collapsed = app.layout_prefs.dock_collapsed;

    let list_panel = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(nav_width))
        .h_full()
        .bg(studio_surface())
        .border_r_1()
        .border_color(studio_border())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(40.0))
                .px(px(SPACE_3))
                .border_b_1()
                .border_color(studio_border())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SPACE_2))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(studio_text())
                                .child("Minérios"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(studio_muted())
                                .child(format!("{ore_count}")),
                        ),
                )
                .child(
                    Button::new("ore-add")
                        .label("+")
                        .h(px(CONTROL_HEIGHT))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_ore_from_preset(OrePresetKind::CommonVein, window, cx);
                        })),
                ),
        )
        .child(
            div()
                .px(px(SPACE_2))
                .py(px(SPACE_2))
                .child(Input::new(&app.ore_editor.filter_input)),
        )
        .child(
            div()
                .id("ores-list-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .px(px(SPACE_2))
                .gap(px(2.0))
                .overflow_y_scroll()
                .when(visible_indices.is_empty(), |column| {
                    column.child(
                        div()
                            .p(px(SPACE_2))
                            .text_xs()
                            .text_color(studio_muted())
                            .child("Nenhum minério corresponde. Limpar filtro."),
                    )
                })
                .children(visible_indices.into_iter().map(|index| {
                    let ore = &app.project.ores[index];
                    let is_selected = index == selected_index;
                    let name = ore.name().to_string();
                    let folder = app
                        .project
                        .folders
                        .collection(FolderCollection::Ores)
                        .folder_of(&name)
                        .map(str::to_string);
                    let row_label = match folder {
                        Some(f) => format!("{f} / {name}"),
                        None => name,
                    };
                    div()
                        .id(SharedString::from(format!("ore-row-{index}")))
                        .flex()
                        .items_center()
                        .justify_between()
                        .h(px(CONTROL_HEIGHT))
                        .px(px(SPACE_2))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .text_sm()
                        .bg(if is_selected {
                            studio_selection_bg()
                        } else {
                            studio_surface()
                        })
                        .when(is_selected, |el| el.border_1().border_color(studio_accent()))
                        .hover(|style| style.bg(studio_raised()))
                        .text_color(studio_text())
                        .child(row_label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.ore_editor.selected = index;
                            this.sync_ore_controls(window, cx);
                            cx.notify();
                        }))
                })),
        );

    let toolbar = render_workspace_toolbar(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .gap(px(SPACE_2))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(studio_text())
                    .child("Corte Vertical (X × Y)"),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(SPACE_2))
                    .child(
                        div()
                            .text_xs()
                            .text_color(studio_muted())
                            .child(format!(
                                "Seed {} · Z {}",
                                app.ore_editor.preview_seed, app.ore_editor.preview_slice_z
                            )),
                    )
                    .child(
                        Button::new("ore-slice-dec")
                            .label("Z -8")
                            .h(px(24.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ore_editor.preview_slice_z -= 8;
                                this.ore_editor.preview_dirty = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("ore-slice-inc")
                            .label("Z +8")
                            .h(px(24.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ore_editor.preview_slice_z += 8;
                                this.ore_editor.preview_dirty = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("ore-refresh")
                            .label("Atualizar")
                            .h(px(24.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ore_editor.preview_dirty = true;
                                cx.notify();
                            })),
                    ),
            ),
    );

    let viewport_image = app.ore_editor.preview_image.image();
    let stats_text = match &app.ore_editor.preview_map {
        Some(map) => format!(
            "Voxels de minério: {} · Cavernas: {} · Rocha: {} · Recusados altitude: {} · Recusados ar: {}",
            map.stats.placed_voxels,
            map.stats.cave_cells,
            map.stats.solid_cells,
            map.stats.rejected_altitude,
            map.stats.rejected_air
        ),
        None => "Sem pré-visualização gerada.".to_string(),
    };

    let dock = render_bottom_dock(
        "ore-stats-dock",
        "Estatísticas do Corte",
        dock_height,
        dock_collapsed,
        div(),
        div()
            .p(px(SPACE_2))
            .text_xs()
            .text_color(studio_text())
            .child(stats_text),
        |this, start_y, _, _| this.start_dock_resize(start_y),
        |this, _, cx| this.toggle_dock_collapsed(cx),
        cx,
    );

    let center = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(toolbar)
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_1()
                .min_h_0()
                .p(px(SPACE_3))
                .bg(studio_field())
                .when_some(viewport_image, |el, image| {
                    el.child(img(image).w_full().h_full().object_fit(ObjectFit::Contain))
                }),
        )
        .child(dock);

    let identity_section = render_inspector_section(
        "ore-identity",
        "Identidade e Bloco",
        app.is_section_collapsed("ore-identity"),
        |this, _, cx| this.toggle_section("ore-identity", cx),
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .child(label_field("Nome", Input::new(&app.ore_editor.name_input)))
            .when_some(app.ore_editor.name_error.clone(), |el, error| {
                el.child(div().text_xs().text_color(studio_danger()).child(error))
            })
            .child(label_field("Bloco", Input::new(&app.ore_editor.block_input)))
            .child(label_field(
                "Hospedeiros (vírgula)",
                Input::new(&app.ore_editor.hosts_input),
            ))
            .child(label_field(
                "Biomas (vírgula)",
                Input::new(&app.ore_editor.biomes_input),
            )),
        cx,
    )
    .into_any_element();

    let shape_section = if let Some(ore) = &selected_ore {
        let dist_index = ORE_DISTRIBUTIONS
            .iter()
            .position(|kind| *kind == ore.distribution_kind())
            .unwrap_or(0);
        let shape_index = ORE_VEIN_SHAPES
            .iter()
            .position(|shape| *shape == ore.vein_shape())
            .unwrap_or(0);
        let air_index = ORE_AIR_MODES
            .iter()
            .position(|mode| *mode == ore.air_exposure())
            .unwrap_or(0);
        let priority = ore.priority();
        let veins = ore.number("veins_per_chunk").unwrap_or(8.0);
        let chance = ore.number("chance").unwrap_or(1.0);
        render_inspector_section(
            "ore-distribution",
            "Distribuição e Veio",
            app.is_section_collapsed("ore-distribution"),
            |this, _, cx| this.toggle_section("ore-distribution", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child("Distribuição"),
                )
                .child(render_segmented(
                    "ore-dist",
                    &[("uni", "Uniforme"), ("tri", "Triangular")],
                    dist_index,
                    |this, idx, _, cx| {
                        let kind = ORE_DISTRIBUTIONS[idx.min(ORE_DISTRIBUTIONS.len() - 1)];
                        if let Some(ore) = this.project.ores.get_mut(this.ore_editor.selected) {
                            ore.set_distribution(kind, Some(48));
                            this.ore_editor.preview_dirty = true;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    },
                    cx,
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child("Formato do Veio"),
                )
                .child(render_segmented(
                    "ore-shape",
                    &[
                        ("clu", "Cluster"),
                        ("ell", "Elipsoide"),
                        ("sht", "Camada"),
                        ("sct", "Espalhado"),
                    ],
                    shape_index,
                    |this, idx, _, cx| {
                        let shape = ORE_VEIN_SHAPES[idx.min(ORE_VEIN_SHAPES.len() - 1)];
                        if let Some(ore) = this.project.ores.get_mut(this.ore_editor.selected) {
                            ore.set_text("vein_shape", Some(shape));
                            this.ore_editor.preview_dirty = true;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    },
                    cx,
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child("Exposição ao Ar"),
                )
                .child(render_segmented(
                    "ore-air",
                    &[("any", "Qualquer"), ("avd", "Evitar"), ("req", "Exigir")],
                    air_index,
                    |this, idx, _, cx| {
                        let mode = ORE_AIR_MODES[idx.min(ORE_AIR_MODES.len() - 1)];
                        if let Some(ore) = this.project.ores.get_mut(this.ore_editor.selected) {
                            ore.set_text("air_exposure", Some(mode));
                            this.ore_editor.preview_dirty = true;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    },
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .text_xs()
                        .text_color(studio_muted())
                        .child(format!(
                            "Veios/chunk: {veins:.1} · Chance: {chance:.2} · Prioridade: {priority}"
                        )),
                ),
            cx,
        )
        .into_any_element()
    } else {
        div()
            .p(px(SPACE_3))
            .text_xs()
            .text_color(studio_muted())
            .child("Selecione ou crie um minério para editar.")
            .into_any_element()
    };

    let mut root = div()
        .flex()
        .flex_row()
        .size_full()
        .overflow_hidden()
        .child(list_panel)
        .child(center);

    if !inspector_collapsed {
        root = root
            .child(render_vertical_resize_handle(
                "ore-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("ores-inspector-scroll")
                    .flex()
                    .flex_col()
                    .flex_none()
                    .w(px(inspector_width))
                    .h_full()
                    .bg(studio_surface())
                    .border_l_1()
                    .border_color(studio_border())
                    .overflow_y_scroll()
                    .child(identity_section)
                    .child(shape_section)
                    .child(div().h(px(SPACE_4))),
            );
    }

    root
}

fn label_field(label: &'static str, field: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(SPACE_1))
        .child(div().text_xs().text_color(studio_muted()).child(label))
        .child(field)
}
