use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Editor, Input};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::ecs_codegen::{format_native_system_signature_preview, validate_system_query};
use crate::model::{
    ComponentFieldKind, ComponentOrigin, ComponentSchemaAsset, QueryAccessMode, SystemStageSpec,
};
use crate::ui::app_shell::{ListCollectionKind, ListContextMenu, VoxModStudioApp};
use crate::ui::controls::{
    ListPanelRow, render_bottom_dock, render_inspector_section, render_list_panel,
    render_searchable_select, render_segmented, render_vertical_resize_handle,
    render_workspace_toolbar,
};
use crate::ui::theme::{
    RADIUS_CONTROL, RADIUS_PANEL, SPACE_1, SPACE_2, SPACE_3, studio_accent, studio_border,
    studio_control_border, studio_danger, studio_field, studio_muted, studio_ok, studio_raised,
    studio_surface, studio_text,
};

pub fn render_ecs_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let sub_mode_bar = render_segmented(
        "ecs-sub-mode",
        &[("comps", "Componentes"), ("sys", "Sistemas")],
        app.ecs_sub_mode,
        |this, idx, window, cx| {
            this.ecs_sub_mode = idx;
            if idx == 0 {
                this.sync_ecs_component_inputs(window, cx);
            } else {
                this.sync_ecs_system_inputs(window, cx);
                this.sync_ecs_unified_editor(window, cx);
            }
            cx.notify();
        },
        cx,
    )
    .into_any_element();

    if app.ecs_sub_mode == 1 {
        return render_ecs_systems_overview(app, window, sub_mode_bar, cx).into_any_element();
    }

    render_ecs_components_catalog(app, window, sub_mode_bar, cx).into_any_element()
}

fn render_ecs_components_catalog(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    sub_mode_bar: impl IntoElement,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let catalog = app.project.all_component_catalog();
    let filter = app
        .ecs_component_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();
    let origin_filter = app.ecs_origin_filter;

    let filtered: Vec<ComponentSchemaAsset> = catalog
        .iter()
        .filter(|comp| match origin_filter {
            1 => comp.origin == ComponentOrigin::Local,
            2 => comp.origin == ComponentOrigin::Native,
            3 => comp.origin == ComponentOrigin::Dependency,
            _ => true,
        })
        .filter(|comp| {
            filter.is_empty()
                || comp.id.to_lowercase().contains(&filter)
                || comp.display_name.to_lowercase().contains(&filter)
                || comp.category.to_lowercase().contains(&filter)
        })
        .cloned()
        .collect();

    let selected_id = app
        .selected_ecs_component_id
        .clone()
        .filter(|id| catalog.iter().any(|c| &c.id == id))
        .or_else(|| filtered.first().map(|c| c.id.clone()));

    let selected_comp = selected_id
        .as_deref()
        .and_then(|id| catalog.iter().find(|c| c.id == id))
        .cloned();

    let rows: Vec<ListPanelRow> = filtered
        .iter()
        .enumerate()
        .map(|(idx, comp)| ListPanelRow {
            index: idx,
            label: if comp.display_name.is_empty() {
                comp.id.clone()
            } else {
                format!("{} ({})", comp.display_name, comp.id)
            },
            badge: Some(comp.origin.badge().to_string()),
            thumbnail: None,
            swatch: None,
            selected: selected_id.as_deref() == Some(comp.id.as_str()),
        })
        .collect();

    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let inspector_collapsed = app.effective_inspector_collapsed(window);
    let filtered_ids: Vec<String> = filtered.iter().map(|c| c.id.clone()).collect();
    let filtered_ids_ctx = filtered_ids.clone();

    let is_local = selected_comp
        .as_ref()
        .is_some_and(|c| c.origin == ComponentOrigin::Local);
    let header_title = selected_comp
        .as_ref()
        .map(|c| format!("{} [{}]", c.id, c.origin.badge()))
        .unwrap_or_else(|| "Catálogo de Componentes".to_string());

    let mut root = div()
        .flex()
        .flex_row()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .w(px(nav_width))
                .h_full()
                .flex_none()
                .bg(studio_surface())
                .child(
                    div()
                        .px(px(SPACE_2))
                        .pt(px(SPACE_2))
                        .child(render_segmented(
                            "ecs-origin-filter",
                            &[
                                ("all", "Todos"),
                                ("mod", "Mod"),
                                ("nat", "Nativos"),
                                ("dep", "Deps"),
                            ],
                            origin_filter,
                            |this, idx, _, cx| {
                                this.ecs_origin_filter = idx;
                                cx.notify();
                            },
                            cx,
                        )),
                )
                .child(render_list_panel(
                    "ecs-components",
                    "Componentes",
                    rows.len(),
                    "Novo componente",
                    &app.ecs_component_filter_input,
                    "Nenhum componente corresponde.",
                    rows,
                    !filter.is_empty(),
                    |this, window, cx| {
                        this.create_new_ecs_component(window, cx);
                    },
                    move |this, idx, window, cx| {
                        if let Some(id) = filtered_ids.get(idx).cloned() {
                            this.selected_ecs_component_id = Some(id);
                            this.sync_ecs_component_inputs(window, cx);
                            cx.notify();
                        }
                    },
                    move |this, idx, pos, _, cx| {
                        if let Some(id) = filtered_ids_ctx.get(idx).cloned() {
                            this.selected_ecs_component_id = Some(id);
                            this.list_context_menu = Some(ListContextMenu {
                                kind: ListCollectionKind::EcsComponents,
                                index: idx,
                                pos,
                            });
                            cx.notify();
                        }
                    },
                    cx,
                )),
        )
        .child(render_vertical_resize_handle(
            "ecs-nav-resize",
            |this, start_x, _, _| this.start_nav_resize(start_x),
            cx,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(studio_field())
                .border_l_1()
                .border_r_1()
                .border_color(studio_border())
                .child(render_workspace_toolbar(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .gap(px(SPACE_2))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(SPACE_2))
                                .child(sub_mode_bar)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(studio_muted())
                                        .whitespace_nowrap()
                                        .child(header_title),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(SPACE_2))
                                .child(
                                    Button::new("ecs-sync-comps-code")
                                        .label("Atualizar código ECS")
                                        .h(px(28.0))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sync_ecs_components_to_code_action(window, cx);
                                        })),
                                )
                                .when(selected_comp.is_some() && !is_local, |el| {
                                    el.child(
                                        Button::new("ecs-dup-to-mod")
                                            .label("Duplicar para o mod")
                                            .h(px(28.0))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.duplicate_selected_ecs_component(window, cx);
                                            })),
                                    )
                                })
                                .when(is_local, |el| {
                                    el.child(
                                        Button::new("ecs-add-field")
                                            .label("+ Propriedade")
                                            .h(px(28.0))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.add_field_to_selected_ecs_component(
                                                    window, cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("ecs-delete-comp")
                                            .label("Excluir")
                                            .h(px(28.0))
                                            .text_color(studio_danger())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.delete_selected_ecs_component(window, cx);
                                            })),
                                    )
                                }),
                        ),
                ))
                .child(render_component_editor_body(
                    app,
                    selected_comp.as_ref(),
                    is_local,
                    cx,
                )),
        );

    if !inspector_collapsed {
        let layout_collapsed = app.is_section_collapsed("ecs-layout");
        let usages_collapsed = app.is_section_collapsed("ecs-usages");
        let mono = cx.theme().mono_font_family.clone();
        let (total_size, max_align, trailing_pad, field_count) = selected_comp
            .as_ref()
            .map(|c| {
                let (_, sz, al, pad) = c.sorted_fields_and_layout();
                (sz, al, pad, c.fields.len())
            })
            .unwrap_or((0, 1, 0, 0));
        let usages = selected_comp
            .as_ref()
            .map(|c| app.project.component_usages(&c.id))
            .unwrap_or_default();

        root = root
            .child(render_vertical_resize_handle(
                "ecs-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("ecs-inspector-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .child(render_inspector_section(
                        "ecs-layout",
                        "Layout POD",
                        layout_collapsed,
                        |this, _, cx| this.toggle_section("ecs-layout", cx),
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_1))
                            .text_xs()
                            .child(metric_row(
                                "Tamanho",
                                format!("{total_size} B"),
                                mono.clone(),
                            ))
                            .child(metric_row(
                                "Alinhamento",
                                format!("{max_align} B"),
                                mono.clone(),
                            ))
                            .child(metric_row(
                                "Padding final",
                                format!("{trailing_pad} B"),
                                mono.clone(),
                            ))
                            .child(metric_row("Campos", format!("{field_count}"), mono)),
                        cx,
                    ))
                    .child(render_inspector_section(
                        "ecs-usages",
                        "Usos no Mod",
                        usages_collapsed,
                        |this, _, cx| this.toggle_section("ecs-usages", cx),
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_1))
                            .text_xs()
                            .when(usages.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_color(studio_muted())
                                        .child("Nenhum uso encontrado neste mod."),
                                )
                            })
                            .children(usages.into_iter().map(|usage| {
                                div()
                                    .px(px(SPACE_2))
                                    .py(px(SPACE_1))
                                    .rounded(px(RADIUS_CONTROL))
                                    .bg(studio_raised())
                                    .text_color(studio_text())
                                    .child(usage)
                            })),
                        cx,
                    )),
            );
    }

    root
}

fn render_component_editor_body(
    app: &mut VoxModStudioApp,
    selected: Option<&ComponentSchemaAsset>,
    is_local: bool,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let Some(comp) = selected else {
        return div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(studio_muted())
            .child("Selecione ou crie um componente no catálogo.")
            .into_any_element();
    };

    let mono = cx.theme().mono_font_family.clone();
    let preview = comp.preview_rust_struct();
    let is_tag = comp.is_tag;
    let allows_block = comp.allows_target("block");
    let allows_mob = comp.allows_target("mob");
    let allows_structure = comp.allows_target("structure");
    let fields = comp.fields.clone();

    div()
        .id("ecs-comp-editor-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .p(px(SPACE_3))
        .gap(px(SPACE_3))
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_col()
                .p(px(SPACE_3))
                .gap(px(SPACE_2))
                .rounded(px(RADIUS_PANEL))
                .bg(studio_surface())
                .border_1()
                .border_color(studio_border())
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(studio_text())
                        .child("Metadados do Componente"),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(SPACE_2))
                        .child(labeled_flex_input("ID", &app.ecs_comp_id_input))
                        .child(labeled_flex_input("Struct Rust", &app.ecs_comp_struct_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(SPACE_2))
                        .child(labeled_flex_input("Nome exibido", &app.ecs_comp_display_input))
                        .child(labeled_flex_input("Categoria", &app.ecs_comp_category_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SPACE_3))
                        .pt(px(SPACE_1))
                        .child(
                            Checkbox::new("ecs-comp-is-tag")
                                .label("Tag (ZST, 0 B)")
                                .checked(is_tag)
                                .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                                    if is_local {
                                        this.set_selected_ecs_component_tag(*checked, window, cx);
                                    }
                                })),
                        )
                        .child(
                            Checkbox::new("ecs-target-block")
                                .label("Blocos")
                                .checked(allows_block)
                                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                    if is_local {
                                        this.toggle_ecs_component_target("block", *checked, cx);
                                    }
                                })),
                        )
                        .child(
                            Checkbox::new("ecs-target-mob")
                                .label("Mobs")
                                .checked(allows_mob)
                                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                    if is_local {
                                        this.toggle_ecs_component_target("mob", *checked, cx);
                                    }
                                })),
                        )
                        .child(
                            Checkbox::new("ecs-target-structure")
                                .label("Estruturas")
                                .checked(allows_structure)
                                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                    if is_local {
                                        this.toggle_ecs_component_target(
                                            "structure",
                                            *checked,
                                            cx,
                                        );
                                    }
                                })),
                        ),
                ),
        )
        .when(!is_tag, |el| {
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .p(px(SPACE_3))
                    .gap(px(SPACE_2))
                    .rounded(px(RADIUS_PANEL))
                    .bg(studio_surface())
                    .border_1()
                    .border_color(studio_border())
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(studio_text())
                            .child(format!("Propriedades ({})", fields.len())),
                    )
                    .children(fields.iter().enumerate().map(|(field_idx, field)| {
                        let current_kind = field.kind;
                        let kind_label = current_kind.display_label();
                        let row_inputs = app.ecs_field_inputs.get(field_idx);
                        let is_enum = current_kind == ComponentFieldKind::Enum;
                        div()
                            .flex()
                            .flex_col()
                            .p(px(SPACE_2))
                            .gap(px(SPACE_1))
                            .rounded(px(RADIUS_CONTROL))
                            .bg(studio_raised())
                            .border_1()
                            .border_color(studio_control_border())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(SPACE_2))
                                    .when_some(row_inputs, |r, inputs| {
                                        r.child(div().flex_1().child(Input::new(&inputs.name)))
                                            .child(
                                                div()
                                                    .w(px(120.0))
                                                    .child(Input::new(&inputs.default)),
                                            )
                                    })
                                    .when(is_local, |r| {
                                        r.child(
                                            Button::new(SharedString::from(format!(
                                                "ecs-field-kind-{field_idx}"
                                            )))
                                            .label(kind_label)
                                            .h(px(28.0))
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.cycle_ecs_component_field_kind(
                                                        field_idx, window, cx,
                                                    );
                                                },
                                            )),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "ecs-field-rm-{field_idx}"
                                            )))
                                            .label("×")
                                            .h(px(28.0))
                                            .text_color(studio_danger())
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.remove_ecs_component_field(
                                                        field_idx, window, cx,
                                                    );
                                                },
                                            )),
                                        )
                                    })
                                    .when(!is_local, |r| {
                                        r.child(
                                            div()
                                                .text_xs()
                                                .text_color(studio_accent())
                                                .child(kind_label),
                                        )
                                    }),
                            )
                            .when(is_enum && row_inputs.is_some(), |r| {
                                r.child(labeled_flex_input(
                                    "Variantes (separadas por vírgula)",
                                    &row_inputs.unwrap().enum_variants,
                                ))
                            })
                    })),
            )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .p(px(SPACE_3))
                .gap(px(SPACE_2))
                .rounded(px(RADIUS_PANEL))
                .bg(studio_surface())
                .border_1()
                .border_color(studio_border())
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(studio_text())
                        .child("Pré-visualização Rust"),
                )
                .child(
                    div()
                        .p(px(SPACE_2))
                        .rounded(px(RADIUS_CONTROL))
                        .bg(studio_field())
                        .font_family(mono)
                        .text_xs()
                        .text_color(studio_text())
                        .child(preview),
                ),
        )
        .into_any_element()
}

fn render_ecs_systems_overview(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    sub_mode_bar: impl IntoElement,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    let filter = app
        .ecs_system_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();
    let system_catalog = app.project.all_system_catalog();
    let rows: Vec<ListPanelRow> = system_catalog
        .iter()
        .enumerate()
        .filter(|(_, sys)| filter.is_empty() || sys.id.to_lowercase().contains(&filter))
        .map(|(idx, sys)| ListPanelRow {
            index: idx,
            label: sys.id.clone(),
            badge: Some(if sys.origin == ComponentOrigin::Native {
                "Nativo".to_string()
            } else {
                sys.stage.display_label().to_string()
            }),
            thumbnail: None,
            swatch: None,
            selected: idx == app.selected_ecs_system_index,
        })
        .collect();
    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let dock_collapsed = app.layout_prefs.dock_collapsed;
    let is_manual = app.is_active_ecs_scope_manually_edited();
    let status_label = if is_manual {
        "Editado manualmente"
    } else {
        "Sincronizado"
    };
    let status_color = if is_manual {
        studio_accent()
    } else {
        studio_ok()
    };
    let compile_log = if app.ecs_last_compile_log.is_empty() {
        "Clique em 'Regenerar código' e depois 'Compilar WASM'.".to_string()
    } else {
        app.ecs_last_compile_log.clone()
    };
    let selected_system = system_catalog
        .get(app.selected_ecs_system_index)
        .cloned();
    let catalog = app.project.all_component_catalog();
    let query_issues = selected_system
        .as_ref()
        .filter(|sys| sys.origin == ComponentOrigin::Local)
        .map(|sys| validate_system_query(sys, &catalog))
        .unwrap_or_default();
    let is_native_system = selected_system
        .as_ref()
        .is_some_and(|sys| sys.origin == ComponentOrigin::Native);
    let mod_id = app.project.manifest.id.clone();
    let code_view_label = match (app.ecs_code_view_mode, selected_system.as_ref()) {
        (0, Some(sys)) => format!("ecs/{mod_id}.rs · fn {}", sys.fn_name),
        _ => format!("ecs/{mod_id}.rs (arquivo completo)"),
    };
    let code_view_toggle = if is_native_system {
        div().into_any_element()
    } else {
        render_segmented(
            "ecs-code-view",
            &[("sys", "Sistema"), ("file", "Arquivo completo")],
            app.ecs_code_view_mode,
            |this, idx, window, cx| {
                this.ecs_code_view_mode = idx;
                this.sync_ecs_unified_editor(window, cx);
                cx.notify();
            },
            cx,
        )
        .into_any_element()
    };
    let center_body: AnyElement = if is_native_system {
        let sys = selected_system.as_ref().unwrap();
        let preview = format_native_system_signature_preview(sys, &catalog);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p(px(SPACE_3))
            .gap(px(SPACE_3))
            .bg(studio_field())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(studio_text())
                            .child(format!("Sistema Nativo da Engine — {}", sys.id)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(studio_accent())
                            .child(sys.stage.display_label()),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(studio_muted())
                    .child("Este sistema é executado nativamente em Rust pela Vox Engine e não faz parte do arquivo WASM do mod. Para substituir ou estender seu comportamento, crie um sistema no mod e consulte/modifique os componentes ECS expostos."),
            )
            .child(
                div()
                    .p(px(SPACE_3))
                    .rounded(px(RADIUS_PANEL))
                    .bg(studio_surface())
                    .border_1()
                    .border_color(studio_border())
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(studio_text())
                    .child(preview),
            )
            .into_any_element()
    } else if app.ecs_code_view_mode == 0 && app.ecs_focused_fn_span.is_none() {
        let missing_fn = selected_system
            .as_ref()
            .map(|sys| sys.fn_name.clone())
            .unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(SPACE_2))
            .p(px(SPACE_3))
            .child(
                div()
                    .text_sm()
                    .text_color(studio_muted())
                    .child(format!(
                        "A função '{missing_fn}' ainda não existe em ecs/{mod_id}.rs."
                    )),
            )
            .child(
                Button::new("ecs-show-full-file")
                    .label("Ver arquivo completo")
                    .h(px(28.0))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.ecs_code_view_mode = 1;
                        this.sync_ecs_unified_editor(window, cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(SPACE_3))
                    .py(px(SPACE_1))
                    .bg(studio_surface())
                    .border_b_1()
                    .border_color(studio_border())
                    .font_family(mono.clone())
                    .text_xs()
                    .text_color(studio_muted())
                    .child(code_view_label),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .font_family(mono.clone())
                    .child(
                        Editor::new(&app.ecs_unified_code_editor)
                            .h(relative(1.0))
                            .w_full(),
                    ),
            )
            .into_any_element()
    };

    let mut root = div()
        .flex()
        .flex_row()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .w(px(nav_width))
                .h_full()
                .flex_none()
                .bg(studio_surface())
                .child(render_list_panel(
                    "ecs-systems",
                    "Sistemas",
                    rows.len(),
                    "Novo sistema",
                    &app.ecs_system_filter_input,
                    "Nenhum sistema corresponde.",
                    rows,
                    !filter.is_empty(),
                    |this, window, cx| {
                        this.create_new_ecs_system(window, cx);
                    },
                    |this, idx, window, cx| {
                        this.selected_ecs_system_index = idx;
                        this.sync_ecs_system_inputs(window, cx);
                        this.sync_ecs_unified_editor(window, cx);
                        cx.notify();
                    },
                    |this, idx, pos, _, cx| {
                        this.selected_ecs_system_index = idx;
                        this.list_context_menu = Some(ListContextMenu {
                            kind: ListCollectionKind::EcsSystems,
                            index: idx,
                            pos,
                        });
                        cx.notify();
                    },
                    cx,
                )),
        )
        .child(render_vertical_resize_handle(
            "ecs-sys-nav-resize",
            |this, start_x, _, _| this.start_nav_resize(start_x),
            cx,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(studio_field())
                .border_l_1()
                .border_r_1()
                .border_color(studio_border())
                .child(render_workspace_toolbar(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .gap(px(SPACE_2))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(SPACE_2))
                                .child(sub_mode_bar)
                                .child(code_view_toggle)
                                .when(!is_native_system, |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(status_color)
                                            .whitespace_nowrap()
                                            .child(status_label),
                                    )
                                })
                                .when(!is_native_system && app.ecs_wasm_stale, |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(studio_danger())
                                            .whitespace_nowrap()
                                            .child("WASM desatualizado"),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(SPACE_2))
                                .when(!is_native_system, |el| {
                                    el.child(
                                        Button::new("ecs-regen-code")
                                            .label("Regenerar código")
                                            .h(px(28.0))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.request_regenerate_unified_ecs_code(window, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("ecs-compile-wasm")
                                        .label(if app.ecs_compiling {
                                            "Compilando…"
                                        } else {
                                            "Compilar WASM"
                                        })
                                        .h(px(28.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.compile_unified_ecs_wasm_action(cx);
                                        })),
                                )
                                .child(
                                    Button::new("ecs-open-vscode")
                                        .label("VS Code")
                                        .h(px(28.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_unified_ecs_in_vscode(cx);
                                        })),
                                )
                                .when(!is_native_system, |el| {
                                    el.child(
                                        Button::new("ecs-reload-disk")
                                            .label("Recarregar")
                                            .h(px(28.0))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.reload_unified_ecs_from_disk(window, cx);
                                            })),
                                    )
                                }),
                        ),
                ))
                .when(app.ecs_confirm_regenerate, |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(SPACE_3))
                            .py(px(SPACE_2))
                            .bg(studio_raised())
                            .border_b_1()
                            .border_color(studio_danger())
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(studio_text())
                                    .child(if app.ecs_code_view_mode == 0 {
                                        let sys_id = selected_system
                                            .as_ref()
                                            .map(|s| s.id.as_str())
                                            .unwrap_or("sistema");
                                        format!(
                                            "O sistema '{sys_id}' foi editado manualmente. Regenerar atualizará apenas a assinatura e o registro, preservando o corpo."
                                        )
                                    } else {
                                        format!(
                                            "O arquivo ecs/{mod_id}.rs foi editado manualmente. Regenerar atualizará apenas o boilerplate, preservando seu código."
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(SPACE_2))
                                    .child(
                                        Button::new("ecs-regen-cancel")
                                            .label("Cancelar")
                                            .h(px(24.0))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_regenerate_unified_ecs_code(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("ecs-regen-confirm")
                                            .label("Confirmar regeneração")
                                            .h(px(24.0))
                                            .text_color(studio_danger())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.confirm_regenerate_unified_ecs_code(window, cx);
                                            })),
                                    ),
                            ),
                    )
                })
                .child(center_body)
                .child(render_bottom_dock(
                    "ecs-console",
                    "Console ECS",
                    dock_height,
                    dock_collapsed,
                    div(),
                    div()
                        .id("ecs-console-scroll")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .p(px(SPACE_2))
                        .rounded(px(RADIUS_CONTROL))
                        .bg(studio_field())
                        .border_1()
                        .border_color(studio_border())
                        .overflow_y_scroll()
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono.clone())
                                .text_color(studio_text())
                                .child(compile_log),
                        ),
                    |this, start_y, _, _| this.start_dock_resize(start_y),
                    |this, _, cx| this.toggle_dock_collapsed(cx),
                    cx,
                )),
        );

    if !inspector_collapsed {
        let sys_collapsed = app.is_section_collapsed("ecs-sys-meta");
        let query_collapsed = app.is_section_collapsed("ecs-sys-query");
        let stage_label = selected_system
            .as_ref()
            .map(|sys| sys.stage.display_label())
            .unwrap_or("—");
        let is_custom_interval = matches!(
            selected_system.as_ref().map(|sys| sys.stage),
            Some(SystemStageSpec::FixedCustomInterval { .. })
        );
        let include_entity = selected_system
            .as_ref()
            .is_some_and(|sys| sys.include_entity_id);
        let columns = selected_system
            .as_ref()
            .map(|sys| sys.query.clone())
            .unwrap_or_default();
        let routing_collapsed = app.is_section_collapsed("ecs-sys-routing");
        let routing_event_schema = selected_system
            .as_ref()
            .and_then(|sys| sys.message_read.as_deref())
            .filter(|id| !id.is_empty())
            .and_then(crate::ecs_model::find_native_event);
        let reactive_only = selected_system
            .as_ref()
            .is_some_and(|sys| sys.reactive_only);
        let active_event_filters = selected_system
            .as_ref()
            .map(|sys| sys.event_filters.clone())
            .unwrap_or_default();
        let routing_supported_filters = routing_event_schema
            .map(|schema| schema.supported_filters)
            .unwrap_or(&[]);
        let active_route_kind = routing_supported_filters
            .get(app.ecs_sys_route_kind_index)
            .copied()
            .or_else(|| routing_supported_filters.first().copied());
        let route_kind_segmented = if !is_native_system && routing_supported_filters.len() > 1 {
            let options: Vec<(&'static str, &'static str)> = routing_supported_filters
                .iter()
                .map(|kind| match kind {
                    crate::ecs_model::EventFilterKind::Block => ("blk", kind.short_label()),
                    crate::ecs_model::EventFilterKind::BlockTag => ("tag", kind.short_label()),
                    crate::ecs_model::EventFilterKind::Structure => ("str", kind.short_label()),
                    crate::ecs_model::EventFilterKind::StructureTag => ("stag", kind.short_label()),
                    crate::ecs_model::EventFilterKind::MobSpecies => ("mob", kind.short_label()),
                    crate::ecs_model::EventFilterKind::MobTag => ("mtag", kind.short_label()),
                    crate::ecs_model::EventFilterKind::EntityComponent => ("cmp", kind.short_label()),
                })
                .collect();
            let active_idx = app
                .ecs_sys_route_kind_index
                .min(routing_supported_filters.len().saturating_sub(1));
            Some(
                render_segmented(
                    "ecs-sys-route-kind",
                    &options,
                    active_idx,
                    |this, idx, window, cx| {
                        this.set_ecs_system_route_kind(idx, window, cx);
                    },
                    cx,
                )
                .into_any_element(),
            )
        } else {
            None
        };

        root = root
            .child(render_vertical_resize_handle(
                "ecs-sys-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("ecs-sys-inspector-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .child(render_inspector_section(
                        "ecs-sys-meta",
                        "Sistema",
                        sys_collapsed,
                        |this, _, cx| this.toggle_section("ecs-sys-meta", cx),
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_2))
                            .child(labeled_flex_input("ID do sistema", &app.ecs_sys_id_input))
                            .child(labeled_flex_input("Função Rust", &app.ecs_sys_fn_input))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(SPACE_2))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(studio_muted())
                                            .child("Periodicidade"),
                                    )
                                    .when(!is_native_system, |el| {
                                        el.child(
                                            Button::new("ecs-sys-stage-cycle")
                                                .label(stage_label)
                                                .h(px(26.0))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.cycle_ecs_system_stage(window, cx);
                                                })),
                                        )
                                    })
                                    .when(is_native_system, |el| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .text_color(studio_text())
                                                .child(stage_label),
                                        )
                                    }),
                            )
                            .when(is_custom_interval, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(SPACE_2))
                                        .child(labeled_flex_input(
                                            "Período (ticks)",
                                            &app.ecs_sys_period_input,
                                        ))
                                        .child(labeled_flex_input(
                                            "Fase",
                                            &app.ecs_sys_phase_input,
                                        )),
                                )
                            })
                            .child(
                                Checkbox::new("ecs-sys-entity-id")
                                    .label("Incluir EntityId")
                                    .checked(include_entity)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        this.set_ecs_system_include_entity_id(*checked, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(SPACE_1))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(studio_muted())
                                            .child("Mensagem lida"),
                                    )
                                    .child(render_searchable_select(
                                        &app.ecs_sys_msg_read_select,
                                        "(nenhuma)",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(SPACE_1))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(studio_muted())
                                            .child("Mensagem escrita"),
                                    )
                                    .child(render_searchable_select(
                                        &app.ecs_sys_msg_write_select,
                                        "(nenhuma)",
                                    )),
                            ),
                        cx,
                    ))
                    .when(routing_event_schema.is_some(), |el| {
                        el.child(render_inspector_section(
                            "ecs-sys-routing",
                            "Filtros de Roteamento",
                            routing_collapsed,
                            |this, _, cx| this.toggle_section("ecs-sys-routing", cx),
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(SPACE_2))
                                .child(
                                    Checkbox::new("ecs-sys-reactive-only")
                                        .label("Executar apenas quando houver evento")
                                        .checked(reactive_only)
                                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                            if !is_native_system {
                                                this.set_ecs_system_reactive_only(*checked, cx);
                                            }
                                        })),
                                )
                                .when_some(route_kind_segmented, |el, seg| el.child(seg))
                                .when(!is_native_system && active_route_kind.is_some(), |el| {
                                    let kind = active_route_kind.unwrap();
                                    el.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(SPACE_1))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(render_searchable_select(
                                                        &app.ecs_sys_route_value_select,
                                                        "Selecionar alvo…",
                                                    )),
                                            )
                                            .child(
                                                Button::new("ecs-sys-add-route-filter")
                                                    .label("+ Filtro")
                                                    .h(px(28.0))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(val) = this
                                                            .ecs_sys_route_value_select
                                                            .read(cx)
                                                            .selected_value()
                                                            .cloned()
                                                        {
                                                            this.add_ecs_system_event_filter(
                                                                kind, &val, cx,
                                                            );
                                                        }
                                                    })),
                                            ),
                                    )
                                })
                                .when(active_event_filters.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(studio_muted())
                                            .child("Sem filtros — recebe todos os eventos deste tipo."),
                                    )
                                })
                                .children(
                                    active_event_filters
                                        .into_iter()
                                        .flat_map(|spec| {
                                            let kind = spec.kind;
                                            spec.values.into_iter().map(move |value| (kind, value))
                                        })
                                        .collect::<Vec<_>>()
                                        .into_iter()
                                        .enumerate()
                                        .map(|(idx, (kind, value))| {
                                            let rm_value = value.clone();
                                            let mono_chip = mono.clone();
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .px(px(SPACE_2))
                                                .py(px(SPACE_1))
                                                .gap(px(SPACE_1))
                                                .rounded(px(RADIUS_CONTROL))
                                                .bg(studio_raised())
                                                .border_1()
                                                .border_color(studio_control_border())
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap(px(SPACE_1))
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(studio_accent())
                                                                .child(format!("[{}]", kind.short_label())),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_family(mono_chip)
                                                                .text_xs()
                                                                .text_color(studio_text())
                                                                .child(value),
                                                        ),
                                                )
                                                .when(!is_native_system, |el| {
                                                    el.child(
                                                        Button::new(SharedString::from(format!(
                                                            "ecs-sys-route-rm-{idx}-{rm_value}"
                                                        )))
                                                        .label("×")
                                                        .h(px(22.0))
                                                        .text_color(studio_danger())
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.remove_ecs_system_event_filter_value(
                                                                kind, &rm_value, cx,
                                                            );
                                                        })),
                                                    )
                                                })
                                        }),
                                ),
                            cx,
                        ))
                    })
                    .child(render_inspector_section(
                        "ecs-sys-query",
                        "Colunas da Query",
                        query_collapsed,
                        |this, _, cx| this.toggle_section("ecs-sys-query", cx),
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_2))
                            .when(!is_native_system, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(SPACE_1))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(render_searchable_select(
                                                    &app.ecs_sys_add_col_select,
                                                    "Selecionar componente…",
                                                )),
                                        )
                                        .child(
                                            Button::new("ecs-sys-add-col")
                                                .label("+ Coluna")
                                                .h(px(28.0))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(comp_id) = this
                                                        .ecs_sys_add_col_select
                                                        .read(cx)
                                                        .selected_value()
                                                        .cloned()
                                                    {
                                                        this.add_column_to_selected_ecs_system(
                                                            &comp_id, cx,
                                                        );
                                                    }
                                                })),
                                        ),
                                )
                            })
                            .children(query_issues.into_iter().map(|issue| {
                                div()
                                    .p(px(SPACE_2))
                                    .rounded(px(RADIUS_CONTROL))
                                    .bg(studio_field())
                                    .border_1()
                                    .border_color(studio_danger())
                                    .text_xs()
                                    .text_color(studio_danger())
                                    .child(issue)
                            }))
                            .children(columns.into_iter().enumerate().map(|(col_idx, col)| {
                                let mode_idx = match col.access {
                                    QueryAccessMode::Read => 0,
                                    QueryAccessMode::Write => 1,
                                    QueryAccessMode::With => 2,
                                    QueryAccessMode::Without => 3,
                                };
                                div()
                                    .flex()
                                    .flex_col()
                                    .p(px(SPACE_2))
                                    .gap(px(SPACE_1))
                                    .rounded(px(RADIUS_CONTROL))
                                    .bg(studio_raised())
                                    .border_1()
                                    .border_color(studio_control_border())
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .font_family(mono.clone())
                                                    .text_xs()
                                                    .text_color(studio_text())
                                                    .child(col.component),
                                            )
                                            .when(!is_native_system, |el| {
                                                el.child(
                                                    Button::new(SharedString::from(format!(
                                                        "ecs-sys-col-rm-{col_idx}"
                                                    )))
                                                    .label("×")
                                                    .h(px(22.0))
                                                    .text_color(studio_danger())
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.remove_ecs_system_column(
                                                                col_idx, cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                            })
                                            .when(is_native_system, |el| {
                                                let access_label = match col.access {
                                                    QueryAccessMode::Read => "Ler",
                                                    QueryAccessMode::Write => "Mut",
                                                    QueryAccessMode::With => "Com",
                                                    QueryAccessMode::Without => "Sem",
                                                };
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(studio_accent())
                                                        .child(access_label),
                                                )
                                            }),
                                    )
                                    .when(!is_native_system, |el| {
                                        el.child(render_segmented(
                                            &format!("ecs-sys-col-mode-{col_idx}"),
                                            &[
                                                ("r", "Ler"),
                                                ("w", "Mut"),
                                                ("with", "Com"),
                                                ("without", "Sem"),
                                            ],
                                            mode_idx,
                                            move |this, selected, _, cx| {
                                                let access = match selected {
                                                    1 => QueryAccessMode::Write,
                                                    2 => QueryAccessMode::With,
                                                    3 => QueryAccessMode::Without,
                                                    _ => QueryAccessMode::Read,
                                                };
                                                this.set_ecs_system_column_access(
                                                    col_idx, access, cx,
                                                );
                                            },
                                            cx,
                                        ))
                                    })
                            })),
                        cx,
                    )),
            );
    }

    root
}

fn labeled_flex_input(
    label: &'static str,
    input: &Entity<gpui_kit::component::input::InputState>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(SPACE_1))
        .child(div().text_xs().text_color(studio_muted()).child(label))
        .child(Input::new(input))
}

fn metric_row(label: &'static str, value: String, mono: SharedString) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(div().text_color(studio_muted()).child(label))
        .child(
            div()
                .font_family(mono)
                .text_color(studio_text())
                .child(value),
        )
}
