use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::gl_renderer::OrbitCamera;
use crate::model::{BiomeAsset, BiomeNoiseLayerSpec, BiomeStructureSpawn, NoiseOp, NoiseType};
use crate::noise_preview::NoisePreviewMode;
use crate::ui::app_shell::{
    ActivePopover, DragMode, ListCollectionKind, ListContextMenu, VoxModStudioApp,
};
use crate::ui::controls::{
    ListPanelRow, render_bottom_dock, render_icon_button, render_inspector_section,
    render_list_panel, render_searchable_select, render_segmented, render_vertical_resize_handle,
    render_workspace_toolbar,
};
use crate::ui::theme::{
    RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, studio_border, studio_danger, studio_field,
    studio_muted, studio_raised, studio_surface, studio_text,
};

pub fn render_biomes_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let selected_idx = app
        .selected_biome_index
        .min(app.project.biomes.len().saturating_sub(1));
    let biome_filter = app
        .biome_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();
    let biome_rows: Vec<ListPanelRow> = app
        .project
        .biomes
        .iter()
        .enumerate()
        .filter(|(_, b)| biome_filter.is_empty() || b.name.to_lowercase().contains(&biome_filter))
        .map(|(i, b)| ListPanelRow {
            index: i,
            label: b.name.clone(),
            badge: None,
            thumbnail: None,
            swatch: None,
            selected: i == selected_idx,
        })
        .collect();

    let structure_names = app.project.all_structure_names();
    let current_biome = app.project.biomes.get(selected_idx).cloned();
    let img_2d = app.noise_2d_cache.image();
    let img_cross = app.noise_cross_cache.image();
    let img_chunk_3d = app.biome_chunk_cache.image();
    let stats_text = app
        .last_noise_stats
        .map(|(min_h, mean_h, max_h)| {
            format!(
                "Altura: mín={:.1} · méd={:.1} · máx={:.1}",
                min_h, mean_h, max_h
            )
        })
        .unwrap_or_else(|| "Calculando ruído…".to_string());

    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let dock_collapsed = app.layout_prefs.dock_collapsed;

    let scope_index = match app.noise_params.mode {
        NoisePreviewMode::IsolatedBiome | NoisePreviewMode::SelectedGraph => 0,
        NoisePreviewMode::MultiBiomeWorld => 1,
    };

    let toolbar = render_workspace_toolbar(
        div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .gap(px(SPACE_2))
            .child(
                div()
                    .text_xs()
                    .text_color(studio_muted())
                    .child("Escopo"),
            )
            .child(render_segmented(
                "bio-scope",
                &[("iso", "Bioma Isolado"), ("multi", "Multi-Bioma")],
                scope_index,
                |this, idx, _, cx| {
                    this.noise_params.mode = if idx == 0 {
                        NoisePreviewMode::IsolatedBiome
                    } else {
                        NoisePreviewMode::MultiBiomeWorld
                    };
                    this.noise_dirty = true;
                    cx.notify();
                },
                cx,
            ))
            .child(
                div()
                    .w(px(170.0))
                    .child(render_searchable_select(&app.biome_color_map_select, "Cores")),
            )
            .child(div().flex_1())
            .child(
                Button::new("bio-reset-cam")
                    .label("Reset câmera")
                    .h(px(28.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.biome_chunk_camera = OrbitCamera::for_biome_chunk_128();
                        this.biome_chunk_render_dirty = true;
                        cx.notify();
                    })),
            )
            .child(render_icon_button(
                "bio-noise-cam-overflow",
                IconName::Ellipsis,
                "Parâmetros da câmera de ruído",
                matches!(app.active_popover, Some(ActivePopover::BiomeNoiseCamera { .. })),
                false,
                |this, _, cx| {
                    this.active_popover = Some(ActivePopover::BiomeNoiseCamera {
                        pos: gpui_kit::point(px(620.0), px(80.0)),
                    });
                    cx.notify();
                },
                cx,
            )),
    );

    let dock_header_controls = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .gap(px(SPACE_2))
        .child(
            div()
                .text_xs()
                .text_color(studio_muted())
                .child(stats_text),
        )
        .child(div().flex_1())
        .child(
            Button::new("layer-add")
                .label("+ Camada")
                .h(px(28.0))
                .on_click(cx.listener(|this, _, window, cx| {
                    let idx = this
                        .selected_biome_index
                        .min(this.project.biomes.len().saturating_sub(1));
                    if let Some(biome) = this.project.biomes.get_mut(idx) {
                        biome.layers.push(BiomeNoiseLayerSpec {
                            name: format!("camada_{}", biome.layers.len() + 1),
                            noise_type: NoiseType::Simplex,
                            op: NoiseOp::Add,
                            amplitude: 8.0,
                            frequency: 0.015,
                            octaves: 3,
                        });
                        this.mark_project_dirty();
                        this.mark_biome_visuals_dirty();
                        this.sync_biome_dynamic_inputs(window, cx);
                        cx.notify();
                    }
                })),
        );

    let dock_body = current_biome
        .as_ref()
        .map(|biome| render_noise_layers_dock(app, biome, cx).into_any_element())
        .unwrap_or_else(|| div().into_any_element());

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
                .child(render_list_panel(
                    "biomes",
                    "Biomas",
                    app.project.biomes.len(),
                    "Novo bioma",
                    &app.biome_filter_input,
                    "Nenhum bioma corresponde.",
                    biome_rows,
                    !biome_filter.is_empty(),
                    |this, window, cx| {
                        let default_blk = this
                            .project
                            .blocks
                            .first()
                            .map(|b| b.name.clone())
                            .unwrap_or_else(|| "grama".to_string());
                        let name = format!("bioma_{}", this.project.biomes.len() + 1);
                        this.project
                            .biomes
                            .push(BiomeAsset::default_new(name, default_blk));
                        this.selected_biome_index = this.project.biomes.len() - 1;
                        this.mark_project_dirty();
                        this.mark_biome_visuals_dirty();
                        this.sync_inputs(window, cx);
                        this.sync_biome_dynamic_inputs(window, cx);
                        cx.notify();
                    },
                    |this, idx, window, cx| {
                        this.selected_biome_index = idx;
                        this.mark_biome_visuals_dirty();
                        this.sync_inputs(window, cx);
                        this.sync_biome_dynamic_inputs(window, cx);
                        cx.notify();
                    },
                    |this, idx, pos, _, cx| {
                        this.selected_biome_index = idx;
                        this.active_popover = None;
                        this.list_context_menu = Some(ListContextMenu {
                            kind: ListCollectionKind::Biomes,
                            index: idx,
                            pos,
                        });
                        cx.notify();
                    },
                    cx,
                )),
        )
        .child(render_vertical_resize_handle(
            "biomes-nav-resize",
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
                .overflow_hidden()
                .child(toolbar)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h_0()
                        .p(px(SPACE_2))
                        .gap(px(SPACE_2))
                        .bg(studio_field())
                        .overflow_hidden()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .gap(px(SPACE_2))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(RADIUS_CONTROL))
                                        .border_1()
                                        .border_color(studio_border())
                                        .overflow_hidden()
                                        .when_some(img_2d, |el, img_arc| {
                                            el.child(img(img_arc).max_w_full().max_h_full())
                                        }),
                                )
                                .child(
                                    div()
                                        .h(px(84.0))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(RADIUS_CONTROL))
                                        .border_1()
                                        .border_color(studio_border())
                                        .overflow_hidden()
                                        .when_some(img_cross, |el, img_arc| {
                                            el.child(img(img_arc).max_w_full().max_h_full())
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("biome-chunk-gl-viewport")
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(RADIUS_CONTROL))
                                .border_1()
                                .border_color(studio_border())
                                .overflow_hidden()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, event: &MouseDownEvent, _, _| {
                                        this.drag_mode = DragMode::OrbitBiomeChunk;
                                        this.last_pointer_pos = Some(event.position);
                                    }),
                                )
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(|this, event: &MouseDownEvent, _, _| {
                                        this.drag_mode = DragMode::PanBiomeChunk;
                                        this.last_pointer_pos = Some(event.position);
                                    }),
                                )
                                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                                    if let Some(prev) = this.last_pointer_pos {
                                        let dx = f32::from(event.position.x - prev.x);
                                        let dy = f32::from(event.position.y - prev.y);
                                        if this.drag_mode == DragMode::OrbitBiomeChunk {
                                            this.biome_chunk_camera.yaw += dx * 0.01;
                                            this.biome_chunk_camera.pitch =
                                                (this.biome_chunk_camera.pitch + dy * 0.01)
                                                    .clamp(-1.45, 1.45);
                                            this.last_pointer_pos = Some(event.position);
                                            this.biome_chunk_render_dirty = true;
                                            cx.notify();
                                        } else if this.drag_mode == DragMode::PanBiomeChunk {
                                            let right = this.biome_chunk_camera.yaw.cos();
                                            let forward = this.biome_chunk_camera.yaw.sin();
                                            let scale = this.biome_chunk_camera.distance * 0.0025;
                                            this.biome_chunk_camera.target.x -=
                                                (dx * right - dy * forward) * scale;
                                            this.biome_chunk_camera.target.y += dy * scale;
                                            this.last_pointer_pos = Some(event.position);
                                            this.biome_chunk_render_dirty = true;
                                            cx.notify();
                                        }
                                    }
                                }))
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, _| {
                                        if this.drag_mode == DragMode::OrbitBiomeChunk {
                                            this.drag_mode = DragMode::None;
                                            this.last_pointer_pos = None;
                                        }
                                    }),
                                )
                                .on_mouse_up(
                                    MouseButton::Right,
                                    cx.listener(|this, _, _, _| {
                                        if this.drag_mode == DragMode::PanBiomeChunk {
                                            this.drag_mode = DragMode::None;
                                            this.last_pointer_pos = None;
                                        }
                                    }),
                                )
                                .on_scroll_wheel(cx.listener(
                                    |this, event: &ScrollWheelEvent, _, cx| {
                                        let delta_y = match event.delta {
                                            ScrollDelta::Lines(p) => p.y,
                                            ScrollDelta::Pixels(p) => f32::from(p.y) / 24.0,
                                        };
                                        this.biome_chunk_camera.distance =
                                            (this.biome_chunk_camera.distance - delta_y * 6.0)
                                                .clamp(24.0, 260.0);
                                        this.biome_chunk_render_dirty = true;
                                        cx.notify();
                                    },
                                ))
                                .when_some(img_chunk_3d, |el, img_arc| {
                                    el.child(img(img_arc).max_w_full().max_h_full())
                                }),
                        ),
                )
                .child(render_bottom_dock(
                    "biomes-layers",
                    "Camadas de Ruído",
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
        root = root
            .child(render_vertical_resize_handle(
                "biomes-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("biome-props-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .when_some(current_biome, |el, biome| {
                        el.child(render_biome_inspector(
                            app,
                            &biome,
                            &structure_names,
                            cx,
                        ))
                    }),
            );
    }

    root
}

fn render_noise_layers_dock(
    app: &mut VoxModStudioApp,
    biome: &BiomeAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    div()
        .id("biome-layers-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(SPACE_2))
        .overflow_y_scroll()
        .children(biome.layers.iter().enumerate().map(|(layer_idx, layer)| {
            let layer_inputs = app.biome_layer_inputs.get(layer_idx);
            let type_idx = match layer.noise_type {
                NoiseType::Simplex => 0,
                NoiseType::Perlin => 1,
                NoiseType::Cellular => 2,
            };
            let op_idx = match layer.op {
                NoiseOp::Add => 0,
                NoiseOp::Subtract => 1,
            };

            let mut card = div()
                .flex()
                .flex_col()
                .p(px(SPACE_2))
                .gap(px(SPACE_2))
                .rounded(px(RADIUS_CONTROL))
                .border_1()
                .border_color(studio_border())
                .bg(studio_raised())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SPACE_2))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(if let Some(inputs) = layer_inputs {
                                    Input::new(&inputs.name).into_any_element()
                                } else {
                                    div()
                                        .text_xs()
                                        .text_color(studio_text())
                                        .child(layer.name.clone())
                                        .into_any_element()
                                }),
                        )
                        .child(render_segmented(
                            &format!("layer-type-{}", layer_idx),
                            &[("smp", "Simplex"), ("prl", "Perlin"), ("cel", "Cellular")],
                            type_idx,
                            move |this, idx, _, cx| {
                                let biome_idx = this
                                    .selected_biome_index
                                    .min(this.project.biomes.len().saturating_sub(1));
                                if let Some(biome_ref) = this.project.biomes.get_mut(biome_idx)
                                    && let Some(l) = biome_ref.layers.get_mut(layer_idx)
                                {
                                    l.noise_type = match idx {
                                        0 => NoiseType::Simplex,
                                        1 => NoiseType::Perlin,
                                        _ => NoiseType::Cellular,
                                    };
                                    this.mark_project_dirty();
                                    this.mark_biome_visuals_dirty();
                                    cx.notify();
                                }
                            },
                            cx,
                        ))
                        .child(render_segmented(
                            &format!("layer-op-{}", layer_idx),
                            &[("add", "Add"), ("sub", "Subtract")],
                            op_idx,
                            move |this, idx, _, cx| {
                                let biome_idx = this
                                    .selected_biome_index
                                    .min(this.project.biomes.len().saturating_sub(1));
                                if let Some(biome_ref) = this.project.biomes.get_mut(biome_idx)
                                    && let Some(l) = biome_ref.layers.get_mut(layer_idx)
                                {
                                    l.op = if idx == 0 {
                                        NoiseOp::Add
                                    } else {
                                        NoiseOp::Subtract
                                    };
                                    this.mark_project_dirty();
                                    this.mark_biome_visuals_dirty();
                                    cx.notify();
                                }
                            },
                            cx,
                        ))
                        .child(
                            Button::new(SharedString::from(format!("layer-del-{}", layer_idx)))
                                .ghost()
                                .label("Excluir")
                                .text_color(studio_danger())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let biome_idx = this
                                        .selected_biome_index
                                        .min(this.project.biomes.len().saturating_sub(1));
                                    if let Some(biome_ref) = this.project.biomes.get_mut(biome_idx)
                                        && biome_ref.layers.len() > 1
                                        && layer_idx < biome_ref.layers.len()
                                    {
                                        biome_ref.layers.remove(layer_idx);
                                        this.mark_project_dirty();
                                        this.mark_biome_visuals_dirty();
                                        this.sync_biome_dynamic_inputs(window, cx);
                                        cx.notify();
                                    }
                                })),
                        ),
                );

            if let Some(inputs) = layer_inputs {
                card = card.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(SPACE_2))
                        .child(labeled_input("Amp", &inputs.amplitude, mono.clone()))
                        .child(labeled_input("Freq", &inputs.frequency, mono.clone()))
                        .child(labeled_input("Oct (1..8)", &inputs.octaves, mono.clone())),
                );
            }
            card
        }))
}

fn render_biome_inspector(
    app: &mut VoxModStudioApp,
    biome: &BiomeAsset,
    structure_names: &[String],
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    let climate_collapsed = app.is_section_collapsed("biome-climate");
    let blocks_collapsed = app.is_section_collapsed("biome-blocks");
    let slang_collapsed = app.is_section_collapsed("biome-slang");
    let spawns_collapsed = app.is_section_collapsed("biome-spawns");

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
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACE_1))
                        .child(div().text_xs().text_color(studio_muted()).child("Nome"))
                        .child(Input::new(&app.biome_name_input)),
                ),
        )
        .child(render_inspector_section(
            "biome-climate",
            "Clima e Altura",
            climate_collapsed,
            |this, _, cx| this.toggle_section("biome-climate", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(SPACE_2))
                        .child(labeled_input("Temperatura (-1..1)", &app.biome_temp_input, mono.clone()))
                        .child(labeled_input("Umidade (-1..1)", &app.biome_hum_input, mono.clone())),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(SPACE_2))
                        .child(labeled_input("Altura Base", &app.biome_base_height_input, mono.clone()))
                        .child(labeled_input("Sub. Profundidade", &app.biome_sub_depth_input, mono.clone())),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(SPACE_2))
                        .child(labeled_input("Altura Ideal", &app.biome_ideal_height_input, mono.clone()))
                        .child(labeled_input("Peso Altura", &app.biome_height_weight_input, mono.clone())),
                ),
            cx,
        ))
        .child(render_inspector_section(
            "biome-blocks",
            "Blocos",
            blocks_collapsed,
            |this, _, cx| this.toggle_section("biome-blocks", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACE_1))
                        .child(div().text_xs().text_color(studio_muted()).child("Superfície"))
                        .child(render_searchable_select(
                            &app.biome_surface_select,
                            "Selecionar bloco…",
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACE_1))
                        .child(div().text_xs().text_color(studio_muted()).child("Subsuperfície"))
                        .child(render_searchable_select(
                            &app.biome_subsurface_select,
                            "Selecionar bloco…",
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACE_1))
                        .child(div().text_xs().text_color(studio_muted()).child("Profundo"))
                        .child(render_searchable_select(
                            &app.biome_deep_select,
                            "Selecionar bloco…",
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACE_1))
                        .child(div().text_xs().text_color(studio_muted()).child("Planta"))
                        .child(render_searchable_select(
                            &app.biome_plant_select,
                            "(nenhuma)",
                        )),
                ),
            cx,
        ))
        .child(render_inspector_section(
            "biome-slang",
            "Gerador Slang & Parâmetros Customizados",
            slang_collapsed,
            |this, _, cx| this.toggle_section("biome-slang", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(render_searchable_select(
                    &app.biome_generator_select,
                    "(Padrão)",
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(studio_muted())
                                .child("Parâmetros"),
                        )
                        .child(
                            Button::new("bio-cparam-add")
                                .label("+ Parâmetro")
                                .h(px(24.0))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let idx = this
                                        .selected_biome_index
                                        .min(this.project.biomes.len().saturating_sub(1));
                                    if let Some(b) = this.project.biomes.get_mut(idx) {
                                        b.custom_params.push(1.0);
                                        this.mark_project_dirty();
                                        this.sync_biome_dynamic_inputs(window, cx);
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .children(app.biome_custom_param_inputs.iter().enumerate().map(
                    |(p_idx, input)| {
                        let key_name = format!("param_{}", p_idx);
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(SPACE_1))
                            .child(
                                div()
                                    .w(px(96.0))
                                    .text_xs()
                                    .text_color(studio_text())
                                    .truncate()
                                    .child(key_name),
                            )
                            .child(div().flex_1().font_family(mono.clone()).child(Input::new(input)))
                            .child(
                                Button::new(SharedString::from(format!("bio-cparam-del-{}", p_idx)))
                                    .ghost()
                                    .label("×")
                                    .text_color(studio_danger())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let idx = this
                                            .selected_biome_index
                                            .min(this.project.biomes.len().saturating_sub(1));
                                        if let Some(b) = this.project.biomes.get_mut(idx)
                                            && p_idx < b.custom_params.len()
                                        {
                                            b.custom_params.remove(p_idx);
                                            this.mark_project_dirty();
                                            this.sync_biome_dynamic_inputs(window, cx);
                                            cx.notify();
                                        }
                                    })),
                            )
                    },
                )),
            cx,
        ))
        .child(render_inspector_section(
            "biome-spawns",
            "Spawns de Estruturas",
            spawns_collapsed,
            |this, _, cx| this.toggle_section("biome-spawns", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(
                    Button::new("bio-struct-add")
                        .label("+ Estrutura")
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let default_struct = this
                                .project
                                .all_structure_names()
                                .first()
                                .cloned()
                                .unwrap_or_else(|| "arvore".to_string());
                            let idx = this
                                .selected_biome_index
                                .min(this.project.biomes.len().saturating_sub(1));
                            if let Some(biome_ref) = this.project.biomes.get_mut(idx) {
                                biome_ref.structures.push(BiomeStructureSpawn {
                                    structure: default_struct,
                                    chance_per_mille: 12,
                                    min_terrain_y: 4,
                                    max_terrain_y: 48,
                                });
                                this.mark_project_dirty();
                                this.sync_biome_dynamic_inputs(window, cx);
                                cx.notify();
                            }
                        })),
                )
                .children(biome.structures.iter().enumerate().map(|(s_idx, spawn)| {
                    let struct_thumb = app.structure_thumbnails.get(&spawn.structure).cloned();
                    let spawn_inputs = app.biome_spawn_inputs.get(s_idx);
                    let names_for_cycle = structure_names.to_vec();
                    let mut card = div()
                        .flex()
                        .flex_col()
                        .p(px(SPACE_2))
                        .gap(px(SPACE_1))
                        .rounded(px(RADIUS_CONTROL))
                        .border_1()
                        .border_color(studio_border())
                        .bg(studio_raised())
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(SPACE_2))
                                .child(
                                    div()
                                        .w(px(36.0))
                                        .h(px(36.0))
                                        .rounded(px(2.0))
                                        .bg(studio_field())
                                        .border_1()
                                        .border_color(studio_border())
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when_some(struct_thumb, |el, img_arc| {
                                            el.child(img(img_arc).w(px(36.0)).h(px(36.0)))
                                        }),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("bstruct-cycle-{}", s_idx)))
                                        .label(spawn.structure.clone())
                                        .flex_1()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if names_for_cycle.is_empty() {
                                                return;
                                            }
                                            let biome_idx = this
                                                .selected_biome_index
                                                .min(this.project.biomes.len().saturating_sub(1));
                                            if let Some(biome_ref) =
                                                this.project.biomes.get_mut(biome_idx)
                                                && let Some(sp) = biome_ref.structures.get_mut(s_idx)
                                            {
                                                let cur = names_for_cycle
                                                    .iter()
                                                    .position(|n| n == &sp.structure)
                                                    .unwrap_or(0);
                                                sp.structure = names_for_cycle
                                                    [(cur + 1) % names_for_cycle.len()]
                                                .clone();
                                                this.mark_project_dirty();
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("bstruct-del-{}", s_idx)))
                                        .ghost()
                                        .label("×")
                                        .text_color(studio_danger())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let biome_idx = this
                                                .selected_biome_index
                                                .min(this.project.biomes.len().saturating_sub(1));
                                            if let Some(biome_ref) =
                                                this.project.biomes.get_mut(biome_idx)
                                                && s_idx < biome_ref.structures.len()
                                            {
                                                biome_ref.structures.remove(s_idx);
                                                this.mark_project_dirty();
                                                this.sync_biome_dynamic_inputs(window, cx);
                                                cx.notify();
                                            }
                                        })),
                                ),
                        );

                    if let Some(inputs) = spawn_inputs {
                        card = card.child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(SPACE_1))
                                .child(labeled_input("Chance ‰", &inputs.chance, mono.clone()))
                                .child(labeled_input("Mín Y", &inputs.min_y, mono.clone()))
                                .child(labeled_input("Máx Y", &inputs.max_y, mono.clone())),
                        );
                    }
                    card
                })),
            cx,
        ))
}

fn labeled_input(
    label: &str,
    input: &Entity<InputState>,
    mono: SharedString,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.0))
        .child(
            div()
                .text_xs()
                .text_color(studio_muted())
                .child(label.to_string()),
        )
        .child(div().font_family(mono).child(Input::new(input)))
}
