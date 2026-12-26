use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::model::{ValidationSeverity, WorldgenConfig};
use crate::ui::app_shell::VoxModStudioApp;
use crate::ui::controls::{
    render_bottom_dock, render_inspector_section, render_vertical_resize_handle,
    render_workspace_toolbar,
};
use crate::ui::theme::{
    SPACE_1, SPACE_2, SPACE_3, SPACE_4, studio_accent, studio_danger, studio_field, studio_muted,
    studio_ok, studio_surface, studio_text,
};

pub fn render_manifest_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    let manifest = app.project.manifest.clone();
    let wg = manifest.worldgen.clone().unwrap_or_default();
    let issues = app.validation_issues.clone();
    let error_count = issues
        .iter()
        .filter(|i| i.severity == ValidationSeverity::Error)
        .count();

    let inspector_width = app.layout_prefs.inspector_width;
    let inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let dock_collapsed = app.layout_prefs.dock_collapsed;

    let deps_collapsed = app.is_section_collapsed("manifest-deps");
    let meta_collapsed = app.is_section_collapsed("manifest-meta");

    let dock_header_controls = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_2))
        .child(
            div()
                .text_xs()
                .text_color(if error_count == 0 {
                    studio_ok()
                } else {
                    studio_danger()
                })
                .child(if issues.is_empty() {
                    "✓ Nenhum problema".to_string()
                } else {
                    format!("{} itens ({} erros)", issues.len(), error_count)
                }),
        );

    let dock_body = div()
        .id("manifest-issues-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(SPACE_1))
        .overflow_y_scroll()
        .when(issues.is_empty(), |el| {
            el.child(
                div()
                    .text_xs()
                    .text_color(studio_ok())
                    .child("Nenhum erro ou aviso encontrado. O mod está pronto para exportação."),
            )
        })
        .children(issues.into_iter().map(|issue| {
            let (badge, color) = match issue.severity {
                ValidationSeverity::Error => ("[ERRO]", studio_danger()),
                ValidationSeverity::Warning => ("[AVISO]", studio_accent()),
            };
            div()
                .flex()
                .flex_row()
                .gap(px(SPACE_2))
                .text_xs()
                .child(div().text_color(color).font_weight(FontWeight::SEMIBOLD).child(badge))
                .child(div().flex_none().text_color(studio_muted()).child(issue.scope))
                .child(div().text_color(studio_text()).child(issue.message))
        }));

    let mut root = div()
        .flex()
        .flex_row()
        .size_full()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .child(render_workspace_toolbar(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(studio_text())
                                .child("Manifesto do Mod (mod.json)"),
                        )
                        .child(
                            Button::new("manifest-revalidate")
                                .label("Revalidar Mod")
                                .h(px(28.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.revalidate();
                                    this.status_message = format!(
                                        "Validação concluída: {} avisos/erros",
                                        this.validation_issues.len()
                                    );
                                    cx.notify();
                                })),
                        ),
                ))
                .child(
                    div()
                        .id("manifest-form-scroll")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .p(px(SPACE_4))
                        .gap(px(SPACE_3))
                        .bg(studio_field())
                        .overflow_y_scroll()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .max_w(px(680.0))
                                .gap(px(SPACE_3))
                                .child(field_block("ID do Mod", Input::new(&app.manifest_id_input)))
                                .child(field_block("Nome", Input::new(&app.manifest_name_input)))
                                .child(field_block("Versão", Input::new(&app.manifest_version_input)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .pt(px(SPACE_2))
                                        .gap(px(SPACE_2))
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(studio_text())
                                                .child("Parâmetros Globais de Worldgen"),
                                        )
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
                                                        .child(format!("Seed: {}", wg.seed)),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .gap(px(SPACE_1))
                                                        .child(
                                                            Button::new("wg-seed-dec")
                                                                .label("-100")
                                                                .h(px(24.0))
                                                                .on_click(cx.listener(|this, _, window, cx| {
                                                                    let w = this
                                                                        .project
                                                                        .manifest
                                                                        .worldgen
                                                                        .get_or_insert_with(WorldgenConfig::default);
                                                                    w.seed = w.seed.saturating_sub(100);
                                                                    let seed = w.seed;
                                                                    this.set_preview_seed(seed, window, cx);
                                                                    this.mark_project_dirty();
                                                                    cx.notify();
                                                                })),
                                                        )
                                                        .child(
                                                            Button::new("wg-seed-inc")
                                                                .label("+100")
                                                                .h(px(24.0))
                                                                .on_click(cx.listener(|this, _, window, cx| {
                                                                    let w = this
                                                                        .project
                                                                        .manifest
                                                                        .worldgen
                                                                        .get_or_insert_with(WorldgenConfig::default);
                                                                    w.seed = w.seed.saturating_add(100);
                                                                    let seed = w.seed;
                                                                    this.set_preview_seed(seed, window, cx);
                                                                    this.mark_project_dirty();
                                                                    cx.notify();
                                                                })),
                                                        ),
                                                ),
                                        )
                                        .child(field_block(
                                            "Pipeline (worldgen.pipeline)",
                                            Input::new(&app.manifest_wg_pipeline_input),
                                        ))
                                        .child(field_block(
                                            "Gerador Padrão (worldgen.default_biome_generator)",
                                            Input::new(&app.manifest_wg_default_gen_input),
                                        ))
                                        .child(field_block(
                                            "Grafo de Terreno (terrain_graph)",
                                            Input::new(&app.manifest_wg_terrain_graph_input),
                                        ))
                                        .child(field_block(
                                            "Grafo de Erosão (erosion_graph)",
                                            Input::new(&app.manifest_wg_erosion_graph_input),
                                        ))
                                        .child(field_block(
                                            "Grafo de Temperatura (temperature_graph)",
                                            Input::new(&app.manifest_wg_temperature_graph_input),
                                        ))
                                        .child(field_block(
                                            "Grafo de Umidade (humidity_graph)",
                                            Input::new(&app.manifest_wg_humidity_graph_input),
                                        ))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .gap(px(SPACE_2))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .font_family(mono.clone())
                                                        .child(field_block(
                                                            "Sea Level",
                                                            Input::new(&app.manifest_wg_sea_level_input),
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .font_family(mono.clone())
                                                        .child(field_block(
                                                            "Lapse Rate",
                                                            Input::new(&app.manifest_wg_lapse_rate_input),
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .font_family(mono.clone())
                                                        .child(field_block(
                                                            "Height Scale",
                                                            Input::new(&app.manifest_wg_height_scale_input),
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .font_family(mono.clone())
                                                        .child(field_block(
                                                            "Cliff Slope",
                                                            Input::new(&app.manifest_wg_cliff_slope_input),
                                                        )),
                                                ),
                                        ),
                                ),
                        ),
                )
                .child(render_bottom_dock(
                    "manifest-validation",
                    "Diagnóstico de Validação",
                    dock_height,
                    dock_collapsed,
                    dock_header_controls,
                    dock_body,
                    |this, start_y, _, _| this.start_dock_resize(start_y),
                    |this, _, cx| this.toggle_dock_collapsed(cx),
                    cx,
                )),
        );

    if !inspector_collapsed {
        let deps_text = if manifest.dependencies.is_empty() {
            "(nenhuma)".to_string()
        } else {
            manifest.dependencies.join(", ")
        };
        let source_path = app
            .project
            .source_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(em memória)".to_string());

        root = root
            .child(render_vertical_resize_handle(
                "manifest-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("manifest-inspector-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .child(render_inspector_section(
                        "manifest-deps",
                        "Dependências",
                        deps_collapsed,
                        |this, _, cx| this.toggle_section("manifest-deps", cx),
                        div()
                            .text_xs()
                            .text_color(studio_muted())
                            .child(deps_text),
                        cx,
                    ))
                    .child(render_inspector_section(
                        "manifest-meta",
                        "Metadados do Projeto",
                        meta_collapsed,
                        |this, _, cx| this.toggle_section("manifest-meta", cx),
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_1))
                            .child(info_row("Origem", &source_path, mono.clone()))
                            .child(info_row("Blocos", &app.project.blocks.len().to_string(), mono.clone()))
                            .child(info_row("Biomas", &app.project.biomes.len().to_string(), mono.clone()))
                            .child(info_row(
                                "Estruturas",
                                &(app.project.static_structures.len()
                                    + app.project.procedural_structures.len()
                                    + app.project.wfc_structures.len())
                                .to_string(),
                                mono.clone(),
                            ))
                            .child(info_row("Scripts", &app.project.scripts.len().to_string(), mono.clone()))
                            .child(info_row(
                                "Grafos",
                                &app.project.worldgen_graphs.len().to_string(),
                                mono,
                            )),
                        cx,
                    )),
            );
    }

    root
}

fn field_block(label: &str, control: impl IntoElement) -> impl IntoElement {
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

fn info_row(label: &str, value: &str, mono: SharedString) -> impl IntoElement {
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
                .child(label.to_string()),
        )
        .child(
            div()
                .text_xs()
                .font_family(mono)
                .text_color(studio_text())
                .truncate()
                .child(value.to_string()),
        )
}
