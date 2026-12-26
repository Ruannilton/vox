use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::ecs_modules::{EcsSourceKind, module_path};
use crate::ui::app_shell::{ListCollectionKind, ListContextMenu, VoxModStudioApp};
use crate::ui::controls::{
    ListPanelRow, render_inspector_section, render_list_panel, render_vertical_resize_handle,
    render_workspace_toolbar,
};
use crate::ui::ecs_tab::{
    labeled_flex_input, render_ecs_build_actions, render_ecs_console, render_ecs_source_editor,
};
use crate::ui::theme::{
    SPACE_1, SPACE_2, studio_border, studio_field, studio_muted, studio_surface, studio_text,
};

pub(crate) fn render_ecs_files(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    sub_mode_bar: impl IntoElement,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let filter = app.ecs_source_filter_input.read(cx).value().to_lowercase();
    let mod_id = app.project.manifest.id.clone();
    let names = app.ecs_source_names();
    let rows: Vec<ListPanelRow> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| filter.is_empty() || name.to_lowercase().contains(&filter))
        .map(|(index, name)| ListPanelRow {
            index,
            label: name.rsplit('/').next().unwrap_or(name).to_string(),
            badge: Some(EcsSourceKind::of(name, &mod_id).label().to_string()),
            thumbnail: None,
            swatch: None,
            selected: *name == app.selected_ecs_source,
        })
        .collect();
    let menu_names = names.clone();
    let active_source = app.ecs_active_source.clone();
    let body: AnyElement = match active_source.as_deref() {
        Some(name) => render_ecs_source_editor(app, name, cx).into_any_element(),
        None => div()
            .flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(studio_muted())
            .child("Este mod ainda não tem código ECS. Crie um sistema ou componente para começar.")
            .into_any_element(),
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
                .w(px(app.layout_prefs.nav_width))
                .h_full()
                .flex_none()
                .bg(studio_surface())
                .child(render_list_panel(
                    "ecs-files",
                    "Arquivos",
                    rows.len(),
                    "Novo arquivo compartilhado",
                    &app.ecs_source_filter_input,
                    "Nenhum arquivo corresponde.",
                    rows,
                    !filter.is_empty(),
                    |this, window, cx| this.create_shared_ecs_source(window, cx),
                    move |this, index, window, cx| {
                        if let Some(name) = names.get(index).cloned() {
                            this.select_ecs_source(name, window, cx);
                        }
                    },
                    move |this, index, pos, window, cx| {
                        if let Some(name) = menu_names.get(index).cloned() {
                            this.select_ecs_source(name, window, cx);
                            this.list_context_menu = Some(ListContextMenu {
                                kind: ListCollectionKind::EcsSources,
                                index,
                                pos,
                            });
                        }
                    },
                    cx,
                )),
        )
        .child(render_vertical_resize_handle(
            "ecs-files-nav-resize",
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
                        .child(sub_mode_bar)
                        .child(render_ecs_build_actions(app, cx)),
                ))
                .child(body)
                .child(render_ecs_console(app, window, cx)),
        );

    if !app.effective_inspector_collapsed(window)
        && let Some(name) = active_source
    {
        root = root
            .child(render_vertical_resize_handle(
                "ecs-files-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(render_source_inspector(app, &name, cx));
    }
    root
}

fn render_source_inspector(
    app: &VoxModStudioApp,
    name: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let kind = EcsSourceKind::of(name, &app.project.manifest.id);
    let mono = cx.theme().mono_font_family.clone();
    let users = app.ecs_source_users(name);
    let description = match kind {
        EcsSourceKind::ModuleRoot => {
            "Declara os outros arquivos e registra componentes e sistemas. O Studio mantém essa parte em dia; o que você escrever a mais aqui continua no lugar."
        }
        EcsSourceKind::Component => "Struct de um componente. Os campos vêm da aba Componentes.",
        EcsSourceKind::System => "Função de um sistema. A assinatura vem da aba Sistemas.",
        EcsSourceKind::Shared => "Código comum que qualquer outro arquivo do mod pode usar.",
        EcsSourceKind::Standalone => "Módulo compilado à parte.",
    };
    let details_collapsed = app.is_section_collapsed("ecs-file-details");
    let import_collapsed = app.is_section_collapsed("ecs-file-import");

    div()
        .id("ecs-files-inspector-scroll")
        .flex()
        .flex_col()
        .w(px(app.layout_prefs.inspector_width))
        .h_full()
        .flex_none()
        .bg(studio_surface())
        .overflow_y_scroll()
        .child(render_inspector_section(
            "ecs-file-details",
            "Arquivo",
            details_collapsed,
            |this, _, cx| this.toggle_section("ecs-file-details", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .when(kind == EcsSourceKind::Shared, |el| {
                    el.child(labeled_flex_input("Nome", &app.ecs_source_name_input))
                })
                .child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child(description),
                ),
            cx,
        ))
        .when(kind != EcsSourceKind::ModuleRoot, |el| {
            el.child(render_inspector_section(
                "ecs-file-import",
                "Usar em outro arquivo",
                import_collapsed,
                |this, _, cx| this.toggle_section("ecs-file-import", cx),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_1))
                    .child(
                        div()
                            .text_xs()
                            .font_family(mono.clone())
                            .text_color(studio_text())
                            .child(format!("use {}::*;", module_path(name))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(studio_muted())
                            .child(if users.is_empty() {
                                "Nenhum outro arquivo usa este.".to_string()
                            } else {
                                "Usado por:".to_string()
                            }),
                    )
                    .children(users.into_iter().map(|user| {
                        div()
                            .text_xs()
                            .font_family(mono.clone())
                            .text_color(studio_text())
                            .child(format!("ecs/{user}.rs"))
                    })),
                cx,
            ))
        })
}
