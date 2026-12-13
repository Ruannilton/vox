use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::label::Label;
use gpui_kit::*;

use crate::gl_renderer::OrbitCamera;
use crate::model::{BiomeAsset, BiomeNoiseLayerSpec, BiomeStructureSpawn, NoiseOp, NoiseType};
use crate::noise_preview::{NoiseColorMap, NoisePreviewMode};
use crate::ui::app_shell::{DragMode, VoxModStudioApp};

pub fn render_biomes_tab(
    app: &mut VoxModStudioApp,
    _window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let selected_idx = app
        .selected_biome_index
        .min(app.project.biomes.len().saturating_sub(1));
    let biome_filter = app
        .biome_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();
    let filtered_biomes: Vec<(usize, String)> = app
        .project
        .biomes
        .iter()
        .enumerate()
        .filter(|(_, b)| biome_filter.is_empty() || b.name.to_lowercase().contains(&biome_filter))
        .map(|(i, b)| (i, b.name.clone()))
        .collect();

    let block_names: Vec<String> = app.project.blocks.iter().map(|b| b.name.clone()).collect();
    let structure_names = app.project.all_structure_names();
    let current_biome = app.project.biomes.get(selected_idx).cloned();
    let img_2d = app.noise_2d_cache.image();
    let img_cross = app.noise_cross_cache.image();
    let img_chunk_3d = app.biome_chunk_cache.image();
    let stats_text = app
        .last_noise_stats
        .map(|(min_h, mean_h, max_h)| {
            format!(
                "Altura: min={:.1} | med={:.1} | max={:.1}",
                min_h, mean_h, max_h
            )
        })
        .unwrap_or_else(|| "Calculando ruido...".to_string());

    div()
        .flex()
        .size_full()
        .gap_3()
        .p_3()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_col()
                .w(px(220.0))
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .child(Label::new("Biomas do Mod").text_sm())
                .child(Input::new(&app.biome_filter_input))
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(Button::new("bio-add").primary().label("+ Novo").on_click(
                            cx.listener(|this, _, window, cx| {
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
                            }),
                        ))
                        .child(Button::new("bio-del").label("X").on_click(cx.listener(
                            |this, _, window, cx| {
                                if this.project.biomes.len() > 1
                                    && this.selected_biome_index < this.project.biomes.len()
                                {
                                    this.project.biomes.remove(this.selected_biome_index);
                                    this.selected_biome_index = this
                                        .selected_biome_index
                                        .min(this.project.biomes.len().saturating_sub(1));
                                    this.mark_project_dirty();
                                    this.mark_biome_visuals_dirty();
                                    this.sync_inputs(window, cx);
                                    this.sync_biome_dynamic_inputs(window, cx);
                                    cx.notify();
                                }
                            },
                        ))),
                )
                .child(
                    div()
                        .id("biomes-list-scroll")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap_1()
                        .overflow_y_scroll()
                        .children(filtered_biomes.into_iter().map(|(idx, name)| {
                            let btn = Button::new(("bio-item", idx)).label(name);
                            let btn = if idx == selected_idx {
                                btn.primary()
                            } else {
                                btn
                            };
                            btn.on_click(cx.listener(move |this, _, window, cx| {
                                this.selected_biome_index = idx;
                                this.mark_biome_visuals_dirty();
                                this.sync_inputs(window, cx);
                                this.sync_biome_dynamic_inputs(window, cx);
                                cx.notify();
                            }))
                        })),
                ),
        )
        .child(
            div()
                .id("biome-center-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .gap_3()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.secondary)
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    Label::new("Visualizacao do Ruido & Chunk 3D 128x128")
                                        .text_sm(),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .child(
                                            Button::new("bio-save-edits")
                                                .primary()
                                                .label("Salvar Edicoes")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.save_biomes_edits();
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            Button::new("bio-discard-edits")
                                                .label("Descartar Edicoes")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.discard_biomes_edits(window, cx);
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(labeled_input("Seed", &app.noise_seed_input, 90.0))
                                .child(labeled_input("Cam X", &app.noise_cam_x_input, 80.0))
                                .child(labeled_input("Cam Z", &app.noise_cam_z_input, 80.0))
                                .child(labeled_input("Escala", &app.noise_scale_input, 70.0))
                                .child(
                                    Button::new("noise-mode-iso")
                                        .label("Bioma Isolado")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.noise_params.mode =
                                                NoisePreviewMode::IsolatedBiome;
                                            this.mark_biome_visuals_dirty();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("noise-mode-multi")
                                        .label("Multi-Bioma")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.noise_params.mode =
                                                NoisePreviewMode::MultiBiomeWorld;
                                            this.mark_biome_visuals_dirty();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("noise-cmap-topo")
                                        .label("Topografico")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.noise_params.color_map =
                                                NoiseColorMap::Topographic;
                                            this.noise_dirty = true;
                                            cx.notify();
                                        })),
                                )
                                .child(Button::new("noise-cmap-gray").label("Cinza").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.noise_params.color_map = NoiseColorMap::Grayscale;
                                        this.noise_dirty = true;
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(Label::new(stats_text).text_xs())
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_3()
                                .items_start()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(Label::new("Mapa 2D + Corte 1D").text_xs())
                                        .child(
                                            div()
                                                .w(px(256.0))
                                                .h(px(200.0))
                                                .border_1()
                                                .border_color(theme.border)
                                                .children(img_2d.map(|im| img(im).size_full())),
                                        )
                                        .child(
                                            div()
                                                .w(px(256.0))
                                                .h(px(76.0))
                                                .border_1()
                                                .border_color(theme.border)
                                                .children(img_cross.map(|im| img(im).size_full())),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .flex()
                                                .justify_between()
                                                .items_center()
                                                .child(
                                                    Label::new("Preview 3D Chunk 128x128")
                                                        .text_xs(),
                                                )
                                                .child(
                                                    Button::new("bio-chunk-reset")
                                                        .label("Reset Cam")
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.biome_chunk_camera =
                                                                OrbitCamera::for_biome_chunk_128();
                                                            this.biome_chunk_render_dirty = true;
                                                            cx.notify();
                                                        })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("biome-chunk-gl-viewport")
                                                .w(px(360.0))
                                                .h(px(280.0))
                                                .rounded_sm()
                                                .overflow_hidden()
                                                .border_1()
                                                .border_color(theme.border)
                                                .bg(rgb(0x161b26))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(
                                                        |this, event: &MouseDownEvent, _, _| {
                                                            this.drag_mode =
                                                                if event.modifiers.shift {
                                                                    DragMode::PanBiomeChunk
                                                                } else {
                                                                    DragMode::OrbitBiomeChunk
                                                                };
                                                            this.last_pointer_pos =
                                                                Some(event.position);
                                                        },
                                                    ),
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Right,
                                                    cx.listener(
                                                        |this, event: &MouseDownEvent, _, _| {
                                                            this.drag_mode =
                                                                DragMode::PanBiomeChunk;
                                                            this.last_pointer_pos =
                                                                Some(event.position);
                                                        },
                                                    ),
                                                )
                                                .on_mouse_up(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, _| {
                                                        this.drag_mode = DragMode::None;
                                                        this.last_pointer_pos = None;
                                                    }),
                                                )
                                                .on_mouse_up(
                                                    MouseButton::Right,
                                                    cx.listener(|this, _, _, _| {
                                                        this.drag_mode = DragMode::None;
                                                        this.last_pointer_pos = None;
                                                    }),
                                                )
                                                .on_mouse_move(cx.listener(
                                                    |this, event: &MouseMoveEvent, _, cx| {
                                                        match this.drag_mode {
                                                            DragMode::OrbitBiomeChunk => {
                                                                if let Some(prev) =
                                                                    this.last_pointer_pos
                                                                {
                                                                    let dx: f32 =
                                                                        (event.position.x - prev.x)
                                                                            .into();
                                                                    let dy: f32 =
                                                                        (event.position.y - prev.y)
                                                                            .into();
                                                                    this.biome_chunk_camera
                                                                        .orbit(dx, dy);
                                                                    this.biome_chunk_render_dirty =
                                                                        true;
                                                                    cx.notify();
                                                                }
                                                                this.last_pointer_pos =
                                                                    Some(event.position);
                                                            }
                                                            DragMode::PanBiomeChunk => {
                                                                if let Some(prev) =
                                                                    this.last_pointer_pos
                                                                {
                                                                    let dx: f32 =
                                                                        (event.position.x - prev.x)
                                                                            .into();
                                                                    let dy: f32 =
                                                                        (event.position.y - prev.y)
                                                                            .into();
                                                                    this.biome_chunk_camera
                                                                        .pan(dx, dy);
                                                                    this.biome_chunk_render_dirty =
                                                                        true;
                                                                    cx.notify();
                                                                }
                                                                this.last_pointer_pos =
                                                                    Some(event.position);
                                                            }
                                                            _ => {}
                                                        }
                                                    },
                                                ))
                                                .on_scroll(cx.listener(
                                                    |this, event: &ScrollEvent, _, cx| {
                                                        let delta_y: f32 = match event.delta {
                                                            ScrollDelta::Lines(p) => p.y,
                                                            ScrollDelta::Pixels(p) => {
                                                                f32::from(p.y) / 40.0
                                                            }
                                                        };
                                                        this.biome_chunk_camera.zoom(delta_y);
                                                        this.biome_chunk_render_dirty = true;
                                                        cx.notify();
                                                    },
                                                ))
                                                .children(
                                                    img_chunk_3d.map(|im| img(im).size_full()),
                                                ),
                                        ),
                                ),
                        ),
                )
                .child(render_noise_layers_panel(app, current_biome.as_ref(), cx)),
        )
        .child(
            div()
                .id("biome-props-scroll")
                .flex()
                .flex_col()
                .w(px(370.0))
                .gap_3()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .overflow_y_scroll()
                .child(render_biome_properties(
                    app,
                    current_biome.as_ref(),
                    &block_names,
                    &structure_names,
                    cx,
                )),
        )
}

fn render_noise_layers_panel(
    app: &VoxModStudioApp,
    biome: Option<&BiomeAsset>,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let Some(biome) = biome else {
        return div().child(Label::new("Nenhum bioma selecionado"));
    };

    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary)
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(Label::new(format!(
                    "Micro-Relevo do Bioma ({} camadas de detalhe sobre o relevo global)",
                    biome.layers.len()
                )))
                .child(
                    Button::new("layer-add")
                        .primary()
                        .label("+ Camada")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index)
                            {
                                let next_idx = b.layers.len() + 1;
                                b.layers.push(BiomeNoiseLayerSpec {
                                    name: format!("Camada {}", next_idx),
                                    ..BiomeNoiseLayerSpec::default()
                                });
                                this.mark_project_dirty();
                                this.mark_biome_visuals_dirty();
                                this.sync_biome_dynamic_inputs(window, cx);
                                cx.notify();
                            }
                        })),
                ),
        )
        .children(biome.layers.iter().enumerate().map(|(lidx, layer)| {
            let inputs_opt = app.biome_layer_inputs.get(lidx);
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_sm()
                .bg(theme.background)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .children(inputs_opt.map(|inp| div().flex_1().child(Input::new(&inp.name))))
                        .child(
                            Button::new(("layer-type", lidx))
                                .label(layer.noise_type.as_str().to_string())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(l) = this
                                        .project
                                        .biomes
                                        .get_mut(this.selected_biome_index)
                                        .and_then(|b| b.layers.get_mut(lidx))
                                    {
                                        l.noise_type = match l.noise_type {
                                            NoiseType::Simplex => NoiseType::Perlin,
                                            NoiseType::Perlin => NoiseType::Cellular,
                                            NoiseType::Cellular => NoiseType::Simplex,
                                        };
                                        this.mark_project_dirty();
                                        this.mark_biome_visuals_dirty();
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            Button::new(("layer-op", lidx))
                                .label(layer.op.as_str().to_string())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(l) = this
                                        .project
                                        .biomes
                                        .get_mut(this.selected_biome_index)
                                        .and_then(|b| b.layers.get_mut(lidx))
                                    {
                                        l.op = match l.op {
                                            NoiseOp::Add => NoiseOp::Subtract,
                                            NoiseOp::Subtract => NoiseOp::Add,
                                        };
                                        this.mark_project_dirty();
                                        this.mark_biome_visuals_dirty();
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            Button::new(("layer-del", lidx))
                                .label("X")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(b) =
                                        this.project.biomes.get_mut(this.selected_biome_index)
                                        && lidx < b.layers.len()
                                    {
                                        b.layers.remove(lidx);
                                        this.mark_project_dirty();
                                        this.mark_biome_visuals_dirty();
                                        this.sync_biome_dynamic_inputs(window, cx);
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .children(inputs_opt.map(|inp| {
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(labeled_input("Amp", &inp.amplitude, 80.0))
                        .child(labeled_input("Freq", &inp.frequency, 90.0))
                        .child(labeled_input("Oct (1..8)", &inp.octaves, 65.0))
                }))
        }))
}

fn render_biome_properties(
    app: &VoxModStudioApp,
    biome: Option<&BiomeAsset>,
    block_names: &[String],
    structure_names: &[String],
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let Some(biome) = biome else {
        return div().child(Label::new("Selecione um bioma"));
    };

    let cycle_block = |current: &str| -> String {
        if block_names.is_empty() {
            return current.to_string();
        }
        let pos = block_names
            .iter()
            .position(|b| b == current)
            .map(|i| (i + 1) % block_names.len())
            .unwrap_or(0);
        block_names[pos].clone()
    };

    let next_surface = cycle_block(&biome.surface_block);
    let next_sub = cycle_block(&biome.subsurface_block);
    let next_deep = cycle_block(&biome.deep_block);
    let next_plant = match &biome.plant_block {
        None => block_names.first().cloned(),
        Some(curr) => {
            let idx = block_names.iter().position(|b| b == curr);
            match idx {
                Some(i) if i + 1 < block_names.len() => Some(block_names[i + 1].clone()),
                _ => None,
            }
        }
    };
    let default_struct = structure_names
        .first()
        .cloned()
        .unwrap_or_else(|| "stone_monolith".to_string());

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(Label::new("Nome do Bioma").text_xs())
        .child(Input::new(&app.biome_name_input))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(labeled_input("Temp (-1..1)", &app.biome_temp_input, 90.0))
                .child(labeled_input("Umid (-1..1)", &app.biome_hum_input, 90.0))
                .child(labeled_input(
                    "Altura Base",
                    &app.biome_base_height_input,
                    90.0,
                ))
                .child(labeled_input("Sub Prof.", &app.biome_sub_depth_input, 80.0))
                .child(labeled_input(
                    "Alt. Ideal",
                    &app.biome_ideal_height_input,
                    85.0,
                ))
                .child(labeled_input(
                    "Peso Alt.",
                    &app.biome_height_weight_input,
                    85.0,
                )),
        )
        .child(Label::new("Blocos Utilizados (com preview)").text_sm())
        .child(block_preview_row(
            "bio-surface",
            "Superficie",
            &biome.surface_block,
            app.block_icons.get(&biome.surface_block).cloned(),
            &theme,
            cx.listener(move |this, _, _, cx| {
                if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index) {
                    b.surface_block = next_surface.clone();
                    this.mark_project_dirty();
                    this.mark_biome_visuals_dirty();
                    cx.notify();
                }
            }),
        ))
        .child(block_preview_row(
            "bio-subsurface",
            "Subsuperficie",
            &biome.subsurface_block,
            app.block_icons.get(&biome.subsurface_block).cloned(),
            &theme,
            cx.listener(move |this, _, _, cx| {
                if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index) {
                    b.subsurface_block = next_sub.clone();
                    this.mark_project_dirty();
                    this.mark_biome_visuals_dirty();
                    cx.notify();
                }
            }),
        ))
        .child(block_preview_row(
            "bio-deep",
            "Profundo",
            &biome.deep_block,
            app.block_icons.get(&biome.deep_block).cloned(),
            &theme,
            cx.listener(move |this, _, _, cx| {
                if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index) {
                    b.deep_block = next_deep.clone();
                    this.mark_project_dirty();
                    this.mark_biome_visuals_dirty();
                    cx.notify();
                }
            }),
        ))
        .child(block_preview_row(
            "bio-plant",
            "Planta",
            biome.plant_block.as_deref().unwrap_or("(nenhuma)"),
            biome
                .plant_block
                .as_deref()
                .and_then(|p| app.block_icons.get(p).cloned()),
            &theme,
            cx.listener(move |this, _, _, cx| {
                if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index) {
                    b.plant_block = next_plant.clone();
                    this.mark_project_dirty();
                    cx.notify();
                }
            }),
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_sm()
                .bg(theme.background)
                .child(Label::new("Gerador Slang & Parametros Customizados").text_sm())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(div().flex_1().child(Input::new(&app.biome_generator_input)))
                        .children(biome.generator.clone().map(|gen_name| {
                            Button::new("bio-open-gen-script")
                                .label("Abrir")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_worldgen_script_for_generator(&gen_name, window, cx);
                                }))
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(Button::new("bio-gen-default").label("(Padrao)").on_click(
                            cx.listener(|this, _, window, cx| {
                                if let Some(b) =
                                    this.project.biomes.get_mut(this.selected_biome_index)
                                {
                                    b.generator = None;
                                    this.mark_project_dirty();
                                    this.sync_inputs(window, cx);
                                    cx.notify();
                                }
                            }),
                        ))
                        .children(
                            app.project
                                .detected_biome_generators()
                                .into_iter()
                                .enumerate()
                                .map(|(gidx, gen_name)| {
                                    let gen_click = gen_name.clone();
                                    Button::new(("bio-gen-pick", gidx))
                                        .label(gen_name)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let Some(b) = this
                                                .project
                                                .biomes
                                                .get_mut(this.selected_biome_index)
                                            {
                                                b.generator = Some(gen_click.clone());
                                                this.mark_project_dirty();
                                                this.sync_inputs(window, cx);
                                                cx.notify();
                                            }
                                        }))
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .pt_1()
                        .child(Label::new("custom_params (f32[] BDA)").text_xs())
                        .child(Button::new("bio-cparam-add").label("+ Param").on_click(
                            cx.listener(|this, _, window, cx| {
                                if let Some(b) =
                                    this.project.biomes.get_mut(this.selected_biome_index)
                                {
                                    b.custom_params.push(0.0);
                                    this.mark_project_dirty();
                                    this.sync_biome_dynamic_inputs(window, cx);
                                    cx.notify();
                                }
                            }),
                        )),
                )
                .children(
                    app.biome_custom_param_inputs
                        .iter()
                        .enumerate()
                        .map(|(pidx, inp)| {
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(Label::new(format!("[{}]", pidx)).text_xs())
                                .child(div().flex_1().child(Input::new(inp)))
                                .child(Button::new(("bio-cparam-del", pidx)).label("X").on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        if let Some(b) =
                                            this.project.biomes.get_mut(this.selected_biome_index)
                                            && pidx < b.custom_params.len()
                                        {
                                            b.custom_params.remove(pidx);
                                            this.mark_project_dirty();
                                            this.sync_biome_dynamic_inputs(window, cx);
                                            cx.notify();
                                        }
                                    }),
                                ))
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(Label::new("Estruturas e Frequencia").text_sm())
                .child(
                    Button::new("bio-struct-add")
                        .primary()
                        .label("+ Estrutura")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(b) = this.project.biomes.get_mut(this.selected_biome_index)
                            {
                                b.structures.push(BiomeStructureSpawn {
                                    structure: default_struct.clone(),
                                    ..BiomeStructureSpawn::default()
                                });
                                this.mark_project_dirty();
                                this.biome_chunk_mesh_dirty = true;
                                this.biome_chunk_render_dirty = true;
                                this.sync_biome_dynamic_inputs(window, cx);
                                cx.notify();
                            }
                        })),
                ),
        )
        .children(biome.structures.iter().enumerate().map(|(sidx, entry)| {
            let next_struct = if structure_names.is_empty() {
                entry.structure.clone()
            } else {
                let p = structure_names
                    .iter()
                    .position(|s| s == &entry.structure)
                    .map(|i| (i + 1) % structure_names.len())
                    .unwrap_or(0);
                structure_names[p].clone()
            };
            let struct_thumb = app.structure_thumbnails.get(&entry.structure).cloned();
            let spawn_inputs = app.biome_spawn_inputs.get(sidx);

            div()
                .flex()
                .gap_2()
                .p_2()
                .rounded_sm()
                .bg(theme.background)
                .child(
                    div()
                        .w(px(56.0))
                        .h(px(56.0))
                        .rounded_sm()
                        .overflow_hidden()
                        .border_1()
                        .border_color(theme.border)
                        .bg(rgb(0x161922))
                        .children(struct_thumb.map(|im| img(im).size_full())),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    Button::new(("bstruct-cycle", sidx))
                                        .label(format!(
                                            "{} ({:.1}%)",
                                            entry.structure,
                                            entry.chance_per_mille as f32 / 10.0
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(s) = this
                                                .project
                                                .biomes
                                                .get_mut(this.selected_biome_index)
                                                .and_then(|b| b.structures.get_mut(sidx))
                                            {
                                                s.structure = next_struct.clone();
                                                this.mark_project_dirty();
                                                this.biome_chunk_mesh_dirty = true;
                                                this.biome_chunk_render_dirty = true;
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(Button::new(("bstruct-del", sidx)).label("X").on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        if let Some(b) =
                                            this.project.biomes.get_mut(this.selected_biome_index)
                                            && sidx < b.structures.len()
                                        {
                                            b.structures.remove(sidx);
                                            this.mark_project_dirty();
                                            this.biome_chunk_mesh_dirty = true;
                                            this.biome_chunk_render_dirty = true;
                                            this.sync_biome_dynamic_inputs(window, cx);
                                            cx.notify();
                                        }
                                    }),
                                )),
                        )
                        .children(spawn_inputs.map(|inp| {
                            div()
                                .flex()
                                .gap_1()
                                .child(labeled_input("Chance ‰", &inp.chance, 72.0))
                                .child(labeled_input("Min Y", &inp.min_y, 64.0))
                                .child(labeled_input("Max Y", &inp.max_y, 64.0))
                        })),
                )
        }))
}

fn labeled_input(
    label: &str,
    state: &Entity<gpui_kit::component::input::InputState>,
    width_px: f32,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(width_px))
        .child(Label::new(label.to_string()).text_xs())
        .child(Input::new(state))
}

fn block_preview_row(
    id: &'static str,
    role: &str,
    block_name: &str,
    icon: Option<std::sync::Arc<RenderImage>>,
    theme: &gpui_kit::component::Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(26.0))
                .h(px(26.0))
                .rounded_sm()
                .overflow_hidden()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .children(icon.map(|im| img(im).size_full())),
        )
        .child(
            div().flex_1().child(
                Button::new(id)
                    .label(format!("{}: {}", role, block_name))
                    .on_click(on_click),
            ),
        )
}
