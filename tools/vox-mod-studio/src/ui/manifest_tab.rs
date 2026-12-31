use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use vox_vpack::caves::{CaveConfigDocument, CaveLayerDocument, CaveLayerKind, CaveNoiseType};

use crate::model::{
    UndergroundBiomesWorldgenConfig, ValidationSeverity, WorldgenConfig,
};
use crate::ui::app_shell::VoxModStudioApp;
use crate::ui::controls::{
    render_bottom_dock, render_inspector_section, render_segmented,
    render_vertical_resize_handle, render_workspace_toolbar,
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
                                )
                                .child({
                                    let caves = wg.caves.clone().unwrap_or_default();
                                    let layer_count = caves.layers.len();
                                    div()
                                        .flex()
                                        .flex_col()
                                        .pt(px(SPACE_2))
                                        .gap(px(SPACE_2))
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
                                                        .child("Geração de Cavernas (worldgen.caves)"),
                                                )
                                                .child(
                                                    Button::new("caves-layer-add")
                                                        .label("+ Camada")
                                                        .h(px(24.0))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            let wg = this
                                                                .project
                                                                .manifest
                                                                .worldgen
                                                                .get_or_insert_with(
                                                                    WorldgenConfig::default,
                                                                );
                                                            let caves = wg.caves.get_or_insert_with(
                                                                CaveConfigDocument::default,
                                                            );
                                                            if caves.layers.len() < 16 {
                                                                caves.layers.push(
                                                                    CaveLayerDocument {
                                                                        name: format!(
                                                                            "camada_{}",
                                                                            caves.layers.len() + 1
                                                                        ),
                                                                        ..CaveLayerDocument::default()
                                                                    },
                                                                );
                                                                this.mark_project_dirty();
                                                                cx.notify();
                                                            }
                                                        })),
                                                ),
                                        )
                                        .child(
                                            Checkbox::new("caves-enabled")
                                                .label("Ativar cavernas configuráveis")
                                                .checked(caves.enabled)
                                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                                    let wg = this
                                                        .project
                                                        .manifest
                                                        .worldgen
                                                        .get_or_insert_with(
                                                            WorldgenConfig::default,
                                                        );
                                                    let caves = wg
                                                        .caves
                                                        .get_or_insert_with(
                                                            CaveConfigDocument::default,
                                                        );
                                                    caves.enabled = *checked;
                                                    this.mark_project_dirty();
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_family(mono.clone())
                                                .text_color(studio_muted())
                                                .child(format!(
                                                    "Piso {} · Prof. máx. {} · Teto mín. {} · Guarda água {} · Camadas {}",
                                                    caves.world_floor,
                                                    caves.maximum_depth,
                                                    caves.minimum_roof,
                                                    caves.water_guard_radius,
                                                    layer_count
                                                )),
                                        )
                                        .children(caves.layers.into_iter().enumerate().map(
                                            |(layer_idx, layer)| {
                                                let kind_idx = match layer.kind {
                                                    CaveLayerKind::Tunnel => 0,
                                                    CaveLayerKind::Cavern => 1,
                                                    CaveLayerKind::Fissure => 2,
                                                };
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(SPACE_2))
                                                    .child(
                                                        Checkbox::new(SharedString::from(format!(
                                                            "cave-layer-en-{layer_idx}"
                                                        )))
                                                        .label(if layer.name.is_empty() {
                                                            format!("Camada {}", layer_idx + 1)
                                                        } else {
                                                            layer.name
                                                        })
                                                        .checked(layer.enabled)
                                                        .on_click(cx.listener(
                                                            move |this, checked: &bool, _, cx| {
                                                                if let Some(layer) = this
                                                                    .project
                                                                    .manifest
                                                                    .worldgen
                                                                    .get_or_insert_with(
                                                                        WorldgenConfig::default,
                                                                    )
                                                                    .caves
                                                                    .get_or_insert_with(
                                                                        CaveConfigDocument::default,
                                                                    )
                                                                    .layers
                                                                    .get_mut(layer_idx)
                                                                {
                                                                    layer.enabled = *checked;
                                                                    this.mark_project_dirty();
                                                                    cx.notify();
                                                                }
                                                            },
                                                        )),
                                                    )
                                                    .child(render_segmented(
                                                        &format!("cave-layer-kind-{layer_idx}"),
                                                        &[
                                                            ("tun", "Túnel"),
                                                            ("cav", "Caverna"),
                                                            ("fis", "Fissura"),
                                                        ],
                                                        kind_idx,
                                                        move |this, idx, _, cx| {
                                                            if let Some(layer) = this
                                                                .project
                                                                .manifest
                                                                .worldgen
                                                                .get_or_insert_with(
                                                                    WorldgenConfig::default,
                                                                )
                                                                .caves
                                                                .get_or_insert_with(
                                                                    CaveConfigDocument::default,
                                                                )
                                                                .layers
                                                                .get_mut(layer_idx)
                                                            {
                                                                layer.kind = match idx {
                                                                    1 => CaveLayerKind::Cavern,
                                                                    2 => CaveLayerKind::Fissure,
                                                                    _ => CaveLayerKind::Tunnel,
                                                                };
                                                                this.mark_project_dirty();
                                                                cx.notify();
                                                            }
                                                        },
                                                        cx,
                                                    ))
                                                    .child(
                                                        Button::new(SharedString::from(format!(
                                                            "cave-layer-del-{layer_idx}"
                                                        )))
                                                        .label("Remover")
                                                        .h(px(24.0))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                let caves = this
                                                                    .project
                                                                    .manifest
                                                                    .worldgen
                                                                    .get_or_insert_with(
                                                                        WorldgenConfig::default,
                                                                    )
                                                                    .caves
                                                                    .get_or_insert_with(
                                                                        CaveConfigDocument::default,
                                                                    );
                                                                if layer_idx < caves.layers.len() {
                                                                    caves.layers.remove(layer_idx);
                                                                    this.mark_project_dirty();
                                                                    cx.notify();
                                                                }
                                                            },
                                                        )),
                                                    )
                                            },
                                        ))
                                })
                                .child({
                                    let climate = wg
                                        .underground_biomes
                                        .as_ref()
                                        .map(|u| u.climate.clone())
                                        .unwrap_or_default();
                                    let noise_idx = match climate.noise_type {
                                        CaveNoiseType::Simplex => 0,
                                        CaveNoiseType::Perlin => 1,
                                        CaveNoiseType::Cellular => 2,
                                    };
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
                                                .child("Clima Subterrâneo (worldgen.underground_biomes)"),
                                        )
                                        .child(render_segmented(
                                            "ug-climate-noise",
                                            &[
                                                ("smp", "Simplex"),
                                                ("prl", "Perlin"),
                                                ("cel", "Cellular"),
                                            ],
                                            noise_idx,
                                            |this, idx, _, cx| {
                                                let wg = this
                                                    .project
                                                    .manifest
                                                    .worldgen
                                                    .get_or_insert_with(WorldgenConfig::default);
                                                let ug = wg.underground_biomes.get_or_insert_with(
                                                    || UndergroundBiomesWorldgenConfig {
                                                        climate: Default::default(),
                                                    },
                                                );
                                                ug.climate.noise_type = match idx {
                                                    1 => CaveNoiseType::Perlin,
                                                    2 => CaveNoiseType::Cellular,
                                                    _ => CaveNoiseType::Simplex,
                                                };
                                                this.mark_project_dirty();
                                                cx.notify();
                                            },
                                            cx,
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_family(mono.clone())
                                                .text_color(studio_muted())
                                                .child(format!(
                                                    "Temp {:.4} · Umid {:.4} · Estr. {:.4} · Escala Y {:.2} · Oitavas {}",
                                                    climate.temperature_frequency,
                                                    climate.humidity_frequency,
                                                    climate.weirdness_frequency,
                                                    climate.vertical_scale,
                                                    climate.octaves
                                                )),
                                        )
                                }),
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
                            .child(info_row("Minérios", &app.project.ores.len().to_string(), mono.clone()))
                            .child(info_row("Sons", &app.project.sounds.len().to_string(), mono.clone()))
                            .child(info_row("Amostras", &app.project.sound_samples.len().to_string(), mono.clone()))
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
