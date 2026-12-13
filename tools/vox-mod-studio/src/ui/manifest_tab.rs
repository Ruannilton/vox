use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::label::Label;
use gpui_kit::*;

use crate::model::{ValidationSeverity, WorldgenConfig};
use crate::ui::app_shell::VoxModStudioApp;

pub fn render_manifest_tab(
    app: &mut VoxModStudioApp,
    _window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let theme = cx.theme();
    let manifest = app.project.manifest.clone();
    let wg = manifest.worldgen.clone().unwrap_or_default();
    let issues = app.validation_issues.clone();

    div()
        .flex()
        .flex_1()
        .size_full()
        .gap_4()
        .p_4()
        .overflow_hidden()
        .child(
            div()
                .id("manifest-left-scroll")
                .flex()
                .flex_col()
                .w(px(460.0))
                .gap_3()
                .p_4()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .overflow_y_scroll()
                .child(Label::new("Manifesto do Mod (mod.json)").text_base())
                .child(Label::new("ID do Mod").text_xs())
                .child(Input::new(&app.manifest_id_input))
                .child(Label::new("Nome").text_xs())
                .child(Input::new(&app.manifest_name_input))
                .child(Label::new("Versao").text_xs())
                .child(Input::new(&app.manifest_version_input))
                .child(info_row(
                    "Dependencias",
                    &if manifest.dependencies.is_empty() {
                        "(nenhuma)".to_string()
                    } else {
                        manifest.dependencies.join(", ")
                    },
                ))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .pt_2()
                        .child(
                            Button::new("wg-seed-dec")
                                .label("Seed -100")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let wg = this
                                        .project
                                        .manifest
                                        .worldgen
                                        .get_or_insert_with(WorldgenConfig::default);
                                    wg.seed = wg.seed.saturating_sub(100);
                                    this.noise_params.seed = wg.seed;
                                    this.mark_project_dirty();
                                    this.noise_dirty = true;
                                    cx.notify();
                                })),
                        )
                        .child(Button::new("wg-seed-inc").label("Seed +100").on_click(
                            cx.listener(|this, _, _, cx| {
                                let wg = this
                                    .project
                                    .manifest
                                    .worldgen
                                    .get_or_insert_with(WorldgenConfig::default);
                                wg.seed = wg.seed.saturating_add(100);
                                this.noise_params.seed = wg.seed;
                                this.mark_project_dirty();
                                this.noise_dirty = true;
                                cx.notify();
                            }),
                        )),
                )
                .child(Label::new("Parametros Globais de Worldgen").text_sm())
                .child(Label::new("Pipeline Slang (worldgen.pipeline)").text_xs())
                .child(Input::new(&app.manifest_wg_pipeline_input))
                .child(Label::new("Gerador Padrao (worldgen.default_biome_generator)").text_xs())
                .child(Input::new(&app.manifest_wg_default_gen_input))
                .child(Label::new("Grafo de Relevo (terrain_graph)").text_xs())
                .child(Input::new(&app.manifest_wg_terrain_graph_input))
                .child(Label::new("Grafo de Erosao (erosion_graph)").text_xs())
                .child(Input::new(&app.manifest_wg_erosion_graph_input))
                .child(Label::new("Grafo de Temperatura (temperature_graph)").text_xs())
                .child(Input::new(&app.manifest_wg_temperature_graph_input))
                .child(Label::new("Grafo de Umidade (humidity_graph)").text_xs())
                .child(Input::new(&app.manifest_wg_humidity_graph_input))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .w(px(100.0))
                                .gap_1()
                                .child(Label::new("Sea Level").text_xs())
                                .child(Input::new(&app.manifest_wg_sea_level_input)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .w(px(100.0))
                                .gap_1()
                                .child(Label::new("Lapse Rate").text_xs())
                                .child(Input::new(&app.manifest_wg_lapse_rate_input)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .w(px(100.0))
                                .gap_1()
                                .child(Label::new("Height Scale").text_xs())
                                .child(Input::new(&app.manifest_wg_height_scale_input)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .w(px(100.0))
                                .gap_1()
                                .child(Label::new("Cliff Slope").text_xs())
                                .child(Input::new(&app.manifest_wg_cliff_slope_input)),
                        ),
                )
                .child(info_row("seed", &wg.seed.to_string()))
                .child(info_row(
                    "distortion_strength",
                    &format!("{:.2}", wg.distortion_strength),
                ))
                .child(info_row(
                    "transition_threshold",
                    &format!("{:.3}", wg.transition_threshold),
                ))
                .child(info_row(
                    "temperature_frequency",
                    &format!("{:.5}", wg.temperature_frequency),
                ))
                .child(info_row(
                    "humidity_frequency",
                    &format!("{:.5}", wg.humidity_frequency),
                ))
                .child(info_row(
                    "world_offset",
                    &format!("[{:.1}, {:.1}]", wg.world_offset[0], wg.world_offset[1]),
                ))
                .child(
                    div().flex().gap_2().pt_2().child(
                        Button::new("manifest-revalidate")
                            .primary()
                            .label("Revalidar Mod")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.revalidate();
                                this.status_message = format!(
                                    "Validacao concluida: {} avisos/erros",
                                    this.validation_issues.len()
                                );
                                cx.notify();
                            })),
                    ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_2()
                .p_4()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .child(Label::new(format!(
                    "Diagnostico de Validacao ({} itens)",
                    issues.len()
                )))
                .child(if issues.is_empty() {
                    div()
                        .p_3()
                        .rounded_sm()
                        .bg(theme.background)
                        .child(Label::new(
                            "Nenhum erro ou aviso encontrado. Mod pronto para exportar .vmod.",
                        ))
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(issues.into_iter().map(|issue| {
                            let tag = match issue.severity {
                                ValidationSeverity::Error => "[ERRO]",
                                ValidationSeverity::Warning => "[AVISO]",
                            };
                            div()
                                .p_2()
                                .rounded_sm()
                                .bg(theme.background)
                                .child(Label::new(format!(
                                    "{} [{}] {}",
                                    tag, issue.scope, issue.message
                                )))
                        }))
                }),
        )
}

fn info_row(label: &str, value: &str) -> impl IntoElement {
    div()
        .flex()
        .justify_between()
        .items_center()
        .py_1()
        .child(Label::new(label.to_string()).text_sm())
        .child(Label::new(value.to_string()).text_sm())
}
