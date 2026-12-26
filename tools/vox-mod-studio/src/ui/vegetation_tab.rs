use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::item_folders::FolderCollection;
use crate::model::strip_mod_prefix;
use crate::ui::app_shell::{
    ActivePopover, ListCollectionKind, ListContextMenu, VoxModStudioApp,
};
use crate::ui::app_shell_vegetation::{VegetationInput, VegetationMapDrag, VegetationSelect};
use crate::ui::biomes_tab::next_preview_seed;
use crate::ui::controls::{
    ListPanelRow, render_bottom_dock, render_foldered_list_panel, render_icon_button,
    render_searchable_select, render_segmented, render_vertical_resize_handle,
    render_workspace_toolbar,
};
use crate::ui::folder_list::{folder_actions, foldered_entries};
use crate::ui::theme::{
    CONTROL_HEIGHT, RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, studio_border, studio_field,
    studio_muted, studio_raised_hover, studio_selection_bg, studio_surface, studio_text,
};
use crate::ui::vegetation_form::render_vegetation_form;
use crate::ui::wfc_inspector::render_help;
use crate::vegetation_preview::{SELECTED_PLANT_COLOR, VegetationMap, condition_label};

const SIDE_OPTIONS: [(&str, &str); 3] = [("128", "128"), ("256", "256"), ("512", "512")];

pub(crate) fn render_vegetation_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    app.refresh_vegetation_map(window, cx);
    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let is_inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let is_dock_collapsed = app.layout_prefs.dock_collapsed;
    let selected_species = app.selected_vegetation().cloned();

    let mut root = div()
        .flex()
        .flex_row()
        .size_full()
        .overflow_hidden()
        .child(
            div()
                .w(px(nav_width))
                .h_full()
                .flex_none()
                .child(render_species_list(app, cx)),
        )
        .child(render_vertical_resize_handle(
            "vegetation-nav-resize",
            |this: &mut VoxModStudioApp, start_x, _, _| this.start_nav_resize(start_x),
            cx,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .child(render_map_toolbar(app, cx))
                .child(render_map(app, cx))
                .child(render_status_line(app))
                .child(render_bottom_dock(
                    "vegetation-result",
                    "Resultado",
                    dock_height,
                    is_dock_collapsed,
                    render_help(result_summary(app)),
                    render_result(app, cx),
                    |this: &mut VoxModStudioApp, start_y, _, _| this.start_dock_resize(start_y),
                    |this, _, cx| this.toggle_dock_collapsed(cx),
                    cx,
                )),
        );
    if !is_inspector_collapsed {
        root = root
            .child(render_vertical_resize_handle(
                "vegetation-inspector-resize",
                |this: &mut VoxModStudioApp, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("vegetation-form-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .when_some(selected_species, |panel, species| {
                        panel.child(render_vegetation_form(app, &species, cx))
                    }),
            );
    }
    root
}

fn render_species_list(
    app: &VoxModStudioApp,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let editor = &app.vegetation_editor;
    let filter_input = editor.input(VegetationInput::Filter);
    let filter = filter_input.read(cx).value().to_lowercase();
    let rows = app
        .project
        .vegetation
        .iter()
        .enumerate()
        .filter(|(_, species)| filter.is_empty() || species.name().to_lowercase().contains(&filter))
        .map(|(index, species)| ListPanelRow {
            index,
            label: species.name().to_string(),
            badge: None,
            thumbnail: None,
            swatch: None,
            selected: index == editor.selected,
        })
        .collect();
    render_foldered_list_panel(
        "vegetation",
        "Vegetação",
        app.project.vegetation.len(),
        "Nova espécie",
        filter_input,
        "Nenhuma espécie corresponde.",
        foldered_entries(app, FolderCollection::Vegetation, rows, !filter.is_empty()),
        !filter.is_empty(),
        |this: &mut VoxModStudioApp, window, cx| {
            this.active_popover = Some(ActivePopover::AddVegetationMenu {
                pos: window.mouse_position(),
            });
            cx.notify();
        },
        |this, index, window, cx| this.select_vegetation(index, window, cx),
        |this, index, pos, window, cx| {
            this.select_vegetation(index, window, cx);
            this.active_popover = None;
            this.list_context_menu = Some(ListContextMenu {
                kind: ListCollectionKind::Vegetation,
                index,
                pos,
            });
        },
        folder_actions(FolderCollection::Vegetation),
        cx,
    )
    .into_any_element()
}

fn render_map_toolbar(
    app: &VoxModStudioApp,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let map = &app.vegetation_editor.map;
    render_workspace_toolbar(
        div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .gap(px(SPACE_2))
            .child(render_help("Local"))
            .child(div().w(px(168.0)).child(render_searchable_select(
                app.vegetation_editor.select(VegetationSelect::MapPlace),
                "Local do mapa",
            )))
            .child(render_help("Lado"))
            .child(render_segmented(
                "vegetation-map-side",
                &SIDE_OPTIONS,
                map.side_index,
                |this: &mut VoxModStudioApp, index, _, cx| {
                    this.vegetation_editor.map.side_index = index;
                    this.vegetation_editor.map.invalidate();
                    cx.notify();
                },
                cx,
            ))
            .child(render_help("Seed"))
            .child(
                div()
                    .w(px(104.0))
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(Input::new(&app.noise_seed_input)),
            )
            .child(render_icon_button(
                "vegetation-seed-reroll",
                IconName::RefreshCw,
                "Sortear outra seed (só na visualização)",
                false,
                false,
                |this: &mut VoxModStudioApp, window, cx| {
                    let seed = next_preview_seed(this.noise_params.seed);
                    this.set_preview_seed(seed, window, cx);
                },
                cx,
            ))
            .child(
                Checkbox::new("vegetation-dim-rejected")
                    .label("Escurecer onde não nasce")
                    .checked(map.dims_rejected_ground)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.vegetation_editor.map.dims_rejected_ground = *checked;
                        this.vegetation_editor.map.invalidate();
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("vegetation-recenter")
                    .label("Recentralizar")
                    .h(px(CONTROL_HEIGHT))
                    .on_click(cx.listener(|this, _, _, cx| this.recenter_vegetation_map(cx))),
            ),
    )
    .into_any_element()
}

fn render_map(app: &VoxModStudioApp, cx: &mut Context<VoxModStudioApp>) -> AnyElement {
    let map = &app.vegetation_editor.map;
    let entity = cx.entity().clone();
    let side = map.drawn_side();
    let mut origin = map.drawn_origin();
    if let Some(drag) = map.drag {
        origin += drag.current - drag.start;
    }
    div()
        .id("vegetation-map")
        .relative()
        .flex_1()
        .min_h_0()
        .bg(studio_field())
        .overflow_hidden()
        .cursor_grab()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                this.vegetation_editor.map.drag = Some(VegetationMapDrag {
                    start: event.position,
                    current: event.position,
                });
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
            if event.pressed_button.is_none() {
                this.finish_vegetation_map_drag(cx);
            }
            let map = &mut this.vegetation_editor.map;
            match &mut map.drag {
                Some(drag) => drag.current = event.position,
                None => {
                    let hover = map.block_under(event.position);
                    if map.hover == hover {
                        return;
                    }
                    map.hover = hover;
                }
            }
            cx.notify();
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.finish_vegetation_map_drag(cx)),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.finish_vegetation_map_drag(cx)),
        )
        .child(
            canvas(
                |bounds, _, _| bounds,
                move |_, bounds, window, cx| {
                    let is_resized = entity.update(cx, |this, _| {
                        let map = &mut this.vegetation_editor.map;
                        let is_resized = map.bounds != bounds;
                        map.bounds = bounds;
                        is_resized
                    });
                    if is_resized {
                        let entity = entity.clone();
                        window.on_next_frame(move |_, cx| entity.update(cx, |_, cx| cx.notify()));
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .when_some(map.image.image(), |viewport, image| {
            viewport.child(
                div()
                    .absolute()
                    .left(origin.x)
                    .top(origin.y)
                    .size(px(side))
                    .child(img(image).size_full()),
            )
        })
        .when(map.is_outdated(), |viewport| {
            viewport.child(
                div()
                    .absolute()
                    .top(px(SPACE_2))
                    .left(px(SPACE_2))
                    .px(px(SPACE_2))
                    .py(px(SPACE_1))
                    .rounded(px(RADIUS_CONTROL))
                    .bg(studio_surface())
                    .child(render_help("Calculando…")),
            )
        })
        .into_any_element()
}

fn render_status_line(app: &VoxModStudioApp) -> impl IntoElement {
    let map = &app.vegetation_editor.map;
    let [red, green, blue] = SELECTED_PLANT_COLOR.map(u32::from);
    let text = map
        .result
        .as_ref()
        .and_then(|result| describe_column(app, result, map.hover?))
        .unwrap_or_else(|| {
            "Espécie selecionada em destaque. Passe o mouse para ver cada coluna; arraste para mover."
                .to_string()
        });
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .px(px(SPACE_3))
        .py(px(SPACE_1))
        .gap(px(SPACE_2))
        .bg(studio_surface())
        .border_t_1()
        .border_color(studio_border())
        .child(
            div()
                .size(px(SPACE_2))
                .flex_none()
                .rounded_full()
                .bg(rgb(red << 16 | green << 8 | blue)),
        )
        .child(div().min_w_0().truncate().child(render_help(text)))
}

fn render_result(app: &VoxModStudioApp, cx: &mut Context<VoxModStudioApp>) -> AnyElement {
    let Some(map) = app.vegetation_editor.map.result.clone() else {
        return render_help("O mapa aparece aqui em instantes.").into_any_element();
    };
    let total_columns = map.columns.len().max(1);
    let plants = map.plant_counts.iter().filter_map(|&(asset, count)| {
        let species = app.project.vegetation.get(asset)?;
        let is_selected = asset == app.vegetation_editor.selected;
        Some(
            div()
                .id(("vegetation-count", asset))
                .flex()
                .flex_row()
                .justify_between()
                .px(px(SPACE_2))
                .py(px(SPACE_1))
                .rounded(px(RADIUS_CONTROL))
                .cursor_pointer()
                .hover(|style| style.bg(studio_raised_hover()))
                .when(is_selected, |row| row.bg(studio_selection_bg()))
                .text_xs()
                .text_color(studio_text())
                .child(species.name().to_string())
                .child(count.to_string())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_vegetation(asset, window, cx);
                }))
                .into_any_element(),
        )
    });
    let plants: Vec<AnyElement> = plants.collect();
    let reasons = map.selected.iter().flat_map(|selected| {
        selected
            .rejected_columns
            .iter()
            .map(|&(condition, count)| (condition_label(condition), count))
            .chain([("Lugares aceitos", selected.accepted_columns)])
    });
    let reasons: Vec<AnyElement> = reasons
        .map(|(label, count)| {
            div()
                .flex()
                .flex_row()
                .justify_between()
                .px(px(SPACE_2))
                .py(px(SPACE_1))
                .text_xs()
                .text_color(studio_text())
                .child(label)
                .child(format_percent(count, total_columns))
                .into_any_element()
        })
        .collect();
    div()
        .flex()
        .flex_row()
        .flex_1()
        .min_h_0()
        .gap(px(SPACE_3))
        .child(render_result_column("vegetation-counts", "Plantas no mapa", plants))
        .child(render_result_column(
            "vegetation-reasons",
            "Primeira condição que impede, em % do mapa",
            reasons,
        ))
        .child(render_result_column(
            "vegetation-notes",
            "Observações",
            map.notes
                .iter()
                .map(|note| render_help(note.clone()).into_any_element())
                .collect(),
        ))
        .into_any_element()
}

fn render_result_column(id: &'static str, title: &str, rows: Vec<AnyElement>) -> impl IntoElement {
    let is_empty = rows.is_empty();
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .gap(px(SPACE_1))
        .child(div().text_xs().text_color(studio_muted()).child(title.to_string()))
        .child(
            div()
                .id(id)
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(rows)
                .when(is_empty, |column| column.child(render_help("Nenhuma"))),
        )
}

fn result_summary(app: &VoxModStudioApp) -> String {
    let (Some(map), Some(species)) = (&app.vegetation_editor.map.result, app.selected_vegetation())
    else {
        return String::new();
    };
    format!(
        "{}: {} no mapa de {} × {} blocos",
        species.name(),
        map.count_of(app.vegetation_editor.selected),
        map.side,
        map.side
    )
}

fn describe_column(app: &VoxModStudioApp, map: &VegetationMap, local: [i32; 2]) -> Option<String> {
    let ([world_x, world_z], column) = map.column_at(local)?;
    let mut parts = vec![format!("X {world_x} · Z {world_z} · chão em Y {}", column.height)];
    let mod_id = &app.project.manifest.id;
    let names = [
        map.biome_names.get(column.biome_index),
        map.block_names.get(column.surface_block),
    ];
    parts.extend(
        names
            .into_iter()
            .flatten()
            .map(|name| strip_mod_prefix(name, mod_id).to_string()),
    );
    if column.water_depth > 0.0 {
        parts.push(format_decimal(f64::from(column.water_depth)) + " de água");
    }
    if let Some(species) = column.plant.and_then(|plant| app.project.vegetation.get(plant)) {
        parts.push(format!("planta: {}", species.name()));
    }
    if let (Some(condition), Some(species)) = (column.unmet_condition, app.selected_vegetation()) {
        parts.push(format!(
            "{} não nasce: {}",
            species.name(),
            condition_label(condition).to_lowercase()
        ));
    }
    Some(parts.join(" · "))
}

fn format_percent(count: usize, total: usize) -> String {
    format_decimal(count as f64 * 100.0 / total as f64) + "%"
}

fn format_decimal(value: f64) -> String {
    format!("{value:.1}").replace('.', ",")
}
