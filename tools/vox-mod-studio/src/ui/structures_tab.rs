use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::label::Label;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::gl_renderer::OrbitCamera;
use crate::model::{
    ProceduralStructureAsset, STRUCTURE_EVENTS, ScriptLanguage, StaticStructureAsset,
    StructureSerializationMode,
};
use crate::ui::app_shell::{DragMode, SelectedStructureKind, VoxModStudioApp};
use crate::voxel_picker::{VoxelTool, apply_box, apply_tool_at, raycast_structure};

pub fn render_structures_tab(
    app: &mut VoxModStudioApp,
    _window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let selected_kind = app.selected_structure;
    let static_names: Vec<String> = app
        .project
        .static_structures
        .iter()
        .map(|s| s.name.clone())
        .collect();
    let procedural_names: Vec<String> = app
        .project
        .procedural_structures
        .iter()
        .map(|p| p.name.clone())
        .collect();
    let block_filter = app
        .structure_block_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();
    let block_palette: Vec<(String, [f32; 4], Option<std::sync::Arc<RenderImage>>)> = app
        .project
        .blocks
        .iter()
        .filter(|b| block_filter.is_empty() || b.name.to_lowercase().contains(&block_filter))
        .map(|b| {
            (
                b.name.clone(),
                app.project.block_preview_color(&b.name),
                app.block_icons.get(&b.name).cloned(),
            )
        })
        .collect();
    let current_static = match selected_kind {
        SelectedStructureKind::Static(idx) => app.project.static_structures.get(idx).cloned(),
        SelectedStructureKind::Procedural(_) => None,
    };
    let current_procedural = match selected_kind {
        SelectedStructureKind::Procedural(idx) => {
            app.project.procedural_structures.get(idx).cloned()
        }
        SelectedStructureKind::Static(_) => None,
    };
    let gameplay_mode = app.gameplay_mode;
    let sim_tick_playing = app.sim_tick_playing;
    let sim_tick_count = app.sim_tick_count;
    let sim_seed = app.sim_seed;
    let sim_logs_text = if app.sim_event_logs.is_empty() {
        "Logs de simulacao: clique em on_generate, on_load, Play ou Habilitar Gameplay."
            .to_string()
    } else {
        app.sim_event_logs.join("\n")
    };
    let preview_img = app.structure_viewport_cache.image();
    let active_tool = app.active_tool;
    let active_brush = app.brush_block.clone();
    let active_brush_icon = active_brush
        .as_deref()
        .and_then(|name| app.block_icons.get(name).cloned());
    let active_brush_swatch = active_brush.as_deref().map(|name| {
        let rgba = app.project.block_preview_color(name);
        rgb(
            (((rgba[0] * 255.0) as u32) << 16)
                | (((rgba[1] * 255.0) as u32) << 8)
                | ((rgba[2] * 255.0) as u32),
        )
    });
    let mirror_x = app.mirror_x;
    let mirror_z = app.mirror_z;
    let active_slice_y = app.active_slice_y;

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
                .w(px(240.0))
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .child(Label::new("Estruturas").text_sm())
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            Button::new("struct-add")
                                .primary()
                                .label("+ Estatica")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let name = format!(
                                        "estrutura_{}",
                                        this.project.static_structures.len() + 1
                                    );
                                    let created =
                                        StaticStructureAsset::default_new(name, [5, 5, 5]);
                                    this.project.static_structures.push(created);
                                    let new_idx = this.project.static_structures.len() - 1;
                                    this.mark_project_dirty();
                                    this.thumbnails_dirty = true;
                                    this.select_static_structure(new_idx, window, cx);
                                })),
                        )
                        .child(
                            Button::new("struct-add-dyn")
                                .label("+ Dinamica")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_new_procedural_structure(window, cx);
                                })),
                        )
                        .child(
                            Button::new("struct-del")
                                .label("X")
                                .danger()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.remove_selected_structure(window, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(static_names.into_iter().enumerate().map(|(idx, name)| {
                            let is_sel = selected_kind == SelectedStructureKind::Static(idx);
                            let btn =
                                Button::new(("struct-item", idx)).label(format!("[EST] {}", name));
                            let btn = if is_sel { btn.primary() } else { btn };
                            btn.on_click(cx.listener(move |this, _, window, cx| {
                                this.select_static_structure(idx, window, cx);
                            }))
                        }))
                        .children(procedural_names.into_iter().enumerate().map(|(idx, name)| {
                            let is_sel = selected_kind == SelectedStructureKind::Procedural(idx);
                            let btn = Button::new(("proc-struct-item", idx))
                                .label(format!("[DIN] {}", name));
                            let btn = if is_sel { btn.primary() } else { btn };
                            btn.on_click(cx.listener(move |this, _, window, cx| {
                                this.select_procedural_structure(idx, window, cx);
                            }))
                        })),
                )
                .child(Label::new("Paleta de Blocos").text_sm())
                .child(Input::new(&app.structure_block_filter_input))
                .child(
                    div()
                        .id("struct-palette-scroll")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap_1()
                        .overflow_y_scroll()
                        .children(block_palette.into_iter().enumerate().map(
                            |(idx, (bname, rgba, icon_opt))| {
                                let is_active = active_brush.as_deref() == Some(bname.as_str());
                                let swatch = rgb(
                                    (((rgba[0] * 255.0) as u32) << 16)
                                        | (((rgba[1] * 255.0) as u32) << 8)
                                        | ((rgba[2] * 255.0) as u32),
                                );
                                let name_for_click = bname.clone();
                                let btn = Button::new(("pal-blk", idx)).label(bname);
                                let btn = if is_active { btn.primary() } else { btn };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .rounded_sm()
                                            .overflow_hidden()
                                            .bg(swatch)
                                            .children(icon_opt.map(|ic| img(ic).size_full())),
                                    )
                                    .child(div().flex_1().child(btn.on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.brush_block = Some(name_for_click.clone());
                                            cx.notify();
                                        },
                                    ))))
                            },
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            Button::new("struct-save-edits")
                                .primary()
                                .label("Salvar Edicoes")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.save_structures_edits();
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("struct-discard-edits")
                                .label("Descartar Edicoes")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.discard_structures_edits(window, cx);
                                    cx.notify();
                                })),
                        )
                        .child(tool_button(
                            "tool-attach",
                            "Attach",
                            VoxelTool::Attach,
                            active_tool,
                            cx,
                        ))
                        .child(tool_button(
                            "tool-paint",
                            "Paint",
                            VoxelTool::Paint,
                            active_tool,
                            cx,
                        ))
                        .child(tool_button(
                            "tool-erase",
                            "Erase",
                            VoxelTool::Erase,
                            active_tool,
                            cx,
                        ))
                        .child(tool_button(
                            "tool-boxf",
                            "Box Fill",
                            VoxelTool::BoxFill,
                            active_tool,
                            cx,
                        ))
                        .child(tool_button(
                            "tool-boxe",
                            "Box Erase",
                            VoxelTool::BoxErase,
                            active_tool,
                            cx,
                        ))
                        .child(tool_button(
                            "tool-eye",
                            "Eyedrop",
                            VoxelTool::Eyedropper,
                            active_tool,
                            cx,
                        ))
                        .child(
                            Button::new("tool-mx")
                                .label(if mirror_x { "Mirror X: ON" } else { "Mirror X" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.mirror_x = !this.mirror_x;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("tool-mz")
                                .label(if mirror_z { "Mirror Z: ON" } else { "Mirror Z" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.mirror_z = !this.mirror_z;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("tool-undo")
                                .label("Undo")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(s) = this
                                        .project
                                        .static_structures
                                        .get_mut(this.selected_structure_index)
                                    {
                                        if this.structure_history.undo(&mut s.voxels) {
                                            this.mark_project_dirty();
                                            this.structure_preview_dirty = true;
                                            cx.notify();
                                        }
                                    }
                                })),
                        )
                        .child(
                            Button::new("tool-redo")
                                .label("Redo")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(s) = this
                                        .project
                                        .static_structures
                                        .get_mut(this.selected_structure_index)
                                    {
                                        if this.structure_history.redo(&mut s.voxels) {
                                            this.mark_project_dirty();
                                            this.structure_preview_dirty = true;
                                            cx.notify();
                                        }
                                    }
                                })),
                        )
                        .child(
                            Button::new("tool-slice")
                                .label(match active_slice_y {
                                    None => "Fatia Y: Todas".to_string(),
                                    Some(y) => format!("Fatia Y: {y}"),
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let max_y = this
                                        .project
                                        .static_structures
                                        .get(this.selected_structure_index)
                                        .map(|s| s.size[1].saturating_sub(1))
                                        .unwrap_or(0);
                                    this.active_slice_y = match this.active_slice_y {
                                        None => Some(0),
                                        Some(y) if y < max_y => Some(y + 1),
                                        _ => None,
                                    };
                                    this.structure_preview_dirty = true;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("tool-cam-reset")
                                .label("Reset Cam")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(s) = this
                                        .project
                                        .static_structures
                                        .get(this.selected_structure_index)
                                    {
                                        this.structure_camera = OrbitCamera::for_structure(s.size);
                                        this.structure_preview_dirty = true;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .child(
                    div()
                        .id("structure-gl-viewport")
                        .relative()
                        .w(px(640.0))
                        .h(px(500.0))
                        .rounded_sm()
                        .overflow_hidden()
                        .border_1()
                        .border_color(if gameplay_mode {
                            theme.primary
                        } else {
                            theme.border
                        })
                        .bg(rgb(0x181a22))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                if this.gameplay_mode {
                                    if let Some(hit) = pick_voxel_at_point(this, event.position) {
                                        this.hover_hit = Some(hit);
                                        if hit.hit_solid {
                                            this.gameplay_remove_voxel(hit.voxel, cx);
                                        }
                                    }
                                } else if matches!(
                                    this.selected_structure,
                                    SelectedStructureKind::Static(_)
                                ) {
                                    handle_structure_left_click(this, event.position);
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, event: &MouseDownEvent, _, _| {
                                if this.gameplay_mode {
                                    this.gameplay_right_press_pos = Some(event.position);
                                    this.drag_mode = if event.modifiers.shift {
                                        DragMode::PanStructure
                                    } else {
                                        DragMode::None
                                    };
                                } else {
                                    this.drag_mode = if event.modifiers.shift {
                                        DragMode::PanStructure
                                    } else {
                                        DragMode::OrbitStructure
                                    };
                                }
                                this.last_pointer_pos = Some(event.position);
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Right,
                            cx.listener(|this, event: &MouseUpEvent, _, cx| {
                                if this.gameplay_mode {
                                    if let Some(start_pos) = this.gameplay_right_press_pos.take() {
                                        let dx: f32 = (event.position.x - start_pos.x).into();
                                        let dy: f32 = (event.position.y - start_pos.y).into();
                                        if this.drag_mode == DragMode::None
                                            && (dx * dx + dy * dy).sqrt() < 6.0
                                        {
                                            if let Some(hit) =
                                                pick_voxel_at_point(this, event.position)
                                                    .or_else(|| pick_voxel_at_point(this, start_pos))
                                            {
                                                this.hover_hit = Some(hit);
                                                this.gameplay_place_voxel(hit.adjacent, cx);
                                            }
                                        }
                                    }
                                }
                                this.drag_mode = DragMode::None;
                                this.last_pointer_pos = None;
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                            if this.gameplay_mode && this.drag_mode == DragMode::None {
                                if let Some(start_pos) = this.gameplay_right_press_pos {
                                    let dx: f32 = (event.position.x - start_pos.x).into();
                                    let dy: f32 = (event.position.y - start_pos.y).into();
                                    if (dx * dx + dy * dy).sqrt() >= 6.0 {
                                        this.drag_mode = DragMode::OrbitStructure;
                                        this.last_pointer_pos = Some(event.position);
                                    }
                                }
                            }
                            match this.drag_mode {
                                DragMode::OrbitStructure => {
                                    if let Some(prev) = this.last_pointer_pos {
                                        let dx: f32 = (event.position.x - prev.x).into();
                                        let dy: f32 = (event.position.y - prev.y).into();
                                        this.structure_camera.orbit(dx, dy);
                                        this.structure_preview_dirty = true;
                                        cx.notify();
                                    }
                                    this.last_pointer_pos = Some(event.position);
                                }
                                DragMode::PanStructure => {
                                    if let Some(prev) = this.last_pointer_pos {
                                        let dx: f32 = (event.position.x - prev.x).into();
                                        let dy: f32 = (event.position.y - prev.y).into();
                                        this.structure_camera.pan(dx, dy);
                                        this.structure_preview_dirty = true;
                                        cx.notify();
                                    }
                                    this.last_pointer_pos = Some(event.position);
                                }
                                _ => {
                                    let prev_hit = this.hover_hit;
                                    this.hover_hit = pick_voxel_at_point(this, event.position);
                                    if this.hover_hit != prev_hit {
                                        this.structure_preview_dirty = true;
                                        cx.notify();
                                    }
                                }
                            }
                        }))
                        .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                            let delta_y: f32 = match event.delta {
                                ScrollDelta::Lines(p) => p.y,
                                ScrollDelta::Pixels(p) => f32::from(p.y) / 40.0,
                            };
                            if this.gameplay_mode && !event.modifiers.control {
                                if delta_y.abs() > 0.01 {
                                    let step = if delta_y > 0.0 { -1 } else { 1 };
                                    this.gameplay_cycle_brush(step, cx);
                                }
                            } else {
                                this.structure_camera.zoom(delta_y);
                                this.structure_preview_dirty = true;
                                cx.notify();
                            }
                        }))
                        .child(
                            canvas(
                                {
                                    let view = cx.entity().clone();
                                    move |bounds, _, cx| {
                                        view.update(cx, |this, _| {
                                            this.structure_viewport_bounds = bounds;
                                        });
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .children(preview_img.map(|image| img(image).size_full()))
                        .child(
                            div()
                                .absolute()
                                .top_2()
                                .left_2()
                                .right_2()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .p_1()
                                .rounded_md()
                                .border_1()
                                .border_color(theme.border)
                                .bg(rgba(0x12141ce0))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                                .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                                .on_scroll(|_, _, cx| cx.stop_propagation())
                                .child(
                                    Button::new("sim-on-generate")
                                        .label("on_generate")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.trigger_sim_on_generate(cx);
                                        })),
                                )
                                .child(
                                    Button::new("sim-seed-reroll")
                                        .label(format!("Seed: {}", sim_seed))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.sim_seed = this
                                                .sim_seed
                                                .wrapping_mul(1_664_525)
                                                .wrapping_add(1_013_904_223);
                                            this.trigger_sim_on_generate(cx);
                                        })),
                                )
                                .child(
                                    Button::new("sim-on-load")
                                        .label("on_load")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.trigger_sim_on_load(cx);
                                        })),
                                )
                                .child({
                                    let btn = Button::new("sim-play")
                                        .label("Play")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sim_play_ticks(window, cx);
                                        }));
                                    if sim_tick_playing { btn.primary() } else { btn }
                                })
                                .child(
                                    Button::new("sim-pause")
                                        .label("Pause")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.sim_pause_ticks(cx);
                                        })),
                                )
                                .child(
                                    Button::new("sim-stop-restart")
                                        .label("Stop / Restart")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.sim_stop_restart(cx);
                                        })),
                                )
                                .child(Label::new("Tick(ms):").text_xs())
                                .child(div().w(px(60.0)).child(Input::new(&app.sim_tick_period_input)))
                                .child(Label::new(format!("T:{}", sim_tick_count)).text_xs())
                                .child({
                                    let btn = Button::new("sim-toggle-gameplay")
                                        .label(if gameplay_mode {
                                            "Sair Gameplay (ESC)"
                                        } else {
                                            "Gameplay"
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.toggle_gameplay_mode(window, cx);
                                        }));
                                    if gameplay_mode {
                                        btn.danger()
                                    } else {
                                        btn.primary()
                                    }
                                }),
                        )
                        .when(gameplay_mode, |viewport| {
                            let swatch = active_brush_swatch.unwrap_or_else(|| rgb(0x667085));
                            let brush_label = active_brush
                                .clone()
                                .unwrap_or_else(|| "nenhum".to_string());
                            viewport.child(
                                div()
                                    .absolute()
                                    .bottom_2()
                                    .left_2()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(theme.primary)
                                    .bg(rgba(0x12141ce8))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_mouse_down(MouseButton::Right, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_mouse_up(MouseButton::Right, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_scroll(|_, _, cx| cx.stop_propagation())
                                    .child(
                                        div()
                                            .w(px(36.0))
                                            .h(px(36.0))
                                            .rounded_sm()
                                            .overflow_hidden()
                                            .border_1()
                                            .border_color(theme.border)
                                            .bg(swatch)
                                            .children(
                                                active_brush_icon
                                                    .clone()
                                                    .map(|icon| img(icon).size_full()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(Label::new(brush_label).text_sm())
                                            .child(
                                                Label::new(
                                                    "Scroll: trocar | Esq: remover | Dir: adicionar | ESC: sair",
                                                )
                                                .text_xs(),
                                            ),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .id("sim-log-scroll")
                        .h(px(64.0))
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(theme.border)
                        .overflow_y_scroll()
                        .child(Label::new(sim_logs_text).text_xs()),
                ),
        )
        .child(
            div()
                .id("struct-props-scroll")
                .flex()
                .flex_col()
                .w(px(300.0))
                .gap_3()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .overflow_y_scroll()
                .child(if let Some(proc_struct) = current_procedural.as_ref() {
                    render_procedural_structure_properties(app, proc_struct, cx).into_any_element()
                } else {
                    render_structure_properties(app, current_static.as_ref(), cx).into_any_element()
                }),
        )
}

fn tool_button(
    id: &'static str,
    label: &'static str,
    tool: VoxelTool,
    active_tool: VoxelTool,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let btn = Button::new(id).label(label);
    let btn = if active_tool == tool {
        btn.primary()
    } else {
        btn
    };
    btn.on_click(cx.listener(move |this, _, _, cx| {
        this.active_tool = tool;
        this.box_start = None;
        this.structure_preview_dirty = true;
        cx.notify();
    }))
}

fn render_structure_properties(
    app: &VoxModStudioApp,
    structure: Option<&StaticStructureAsset>,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let Some(structure) = structure else {
        return div().child(Label::new("Nenhuma estrutura selecionada"));
    };

    let ser_label = match structure.serialization_mode {
        StructureSerializationMode::LayersY => "Formato: layers_y",
        StructureSerializationMode::Voxels => "Formato: voxels[]",
    };

    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(Label::new("Nome da Estrutura").text_xs())
        .child(Input::new(&app.structure_name_input))
        .child(Label::new(format!(
            "Voxels solidos: {}",
            structure.solid_count()
        )))
        .child(Label::new("Dimensoes (X:1..32, Y:1..64, Z:1..32)").text_xs())
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("X").text_xs())
                        .child(Input::new(&app.struct_size_x_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("Y").text_xs())
                        .child(Input::new(&app.struct_size_y_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("Z").text_xs())
                        .child(Input::new(&app.struct_size_z_input)),
                ),
        )
        .child(Label::new("Anchor Offset (X, Y, Z)").text_xs())
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("AX").text_xs())
                        .child(Input::new(&app.struct_anchor_x_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("AY").text_xs())
                        .child(Input::new(&app.struct_anchor_y_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("AZ").text_xs())
                        .child(Input::new(&app.struct_anchor_z_input)),
                ),
        )
        .child(
            Checkbox::new("struct-random-yaw")
                .label("Rotacao Aleatoria (random_yaw)")
                .checked(structure.random_yaw)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if let Some(s) = this
                        .project
                        .static_structures
                        .get_mut(this.selected_structure_index)
                    {
                        s.random_yaw = *checked;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                })),
        )
        .child(
            Button::new("struct-ser-mode")
                .label(ser_label)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(s) = this
                        .project
                        .static_structures
                        .get_mut(this.selected_structure_index)
                    {
                        s.serialization_mode = match s.serialization_mode {
                            StructureSerializationMode::LayersY => {
                                StructureSerializationMode::Voxels
                            }
                            StructureSerializationMode::Voxels => {
                                StructureSerializationMode::LayersY
                            }
                        };
                        this.mark_project_dirty();
                        cx.notify();
                    }
                })),
        )
        .child(Label::new("Eventos da Estrutura").text_sm())
        .children(STRUCTURE_EVENTS.iter().enumerate().map(|(eidx, &ev_name)| {
            let enabled = structure.events.iter().any(|e| e == ev_name);
            Checkbox::new(("struct-ev", eidx))
                .label(ev_name)
                .checked(enabled)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    if let Some(s) = this
                        .project
                        .static_structures
                        .get_mut(this.selected_structure_index)
                    {
                        if *checked {
                            if !s.events.iter().any(|e| e == ev_name) {
                                s.events.push(ev_name.to_string());
                            }
                            if ev_name == "on_tick" && s.tick_interval_ms == 0 {
                                s.tick_interval_ms = 1000;
                            }
                        } else {
                            s.events.retain(|e| e != ev_name);
                        }
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }))
        }))
        .child({
            let associated_handler = structure.handler.clone();
            let script_exists = associated_handler
                .as_deref()
                .and_then(|handler| app.find_script_index_by_handler(handler))
                .is_some();
            let available_scripts: Vec<String> = app
                .project
                .scripts
                .iter()
                .map(|script| script.name.clone())
                .collect();

            div()
                .flex()
                .flex_col()
                .gap_1()
                .pt_2()
                .child(
                    Label::new(match &associated_handler {
                        Some(name) => format!("Script associado: {}", name),
                        None => "Script associado: Nenhum".to_string(),
                    })
                    .text_xs(),
                )
                .child(if associated_handler.is_some() {
                    let mut row = div().flex().flex_wrap().gap_1();
                    if script_exists {
                        row = row.child(
                            Button::new("struct-open-script")
                                .label("Abrir Script")
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_script_for_selected_structure(window, cx);
                                })),
                        );
                    } else {
                        row = row
                            .child(
                                Button::new("struct-create-missing-rs")
                                    .label("Criar Script (Rust)")
                                    .primary()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_and_associate_script_for_selected_structure(
                                            ScriptLanguage::Rust,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("struct-create-missing-c")
                                    .label("Criar Script (C)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_and_associate_script_for_selected_structure(
                                            ScriptLanguage::C,
                                            window,
                                            cx,
                                        );
                                    })),
                            );
                    }
                    row.child(
                        Button::new("struct-disassociate-script")
                            .label("Desassociar")
                            .danger()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.disassociate_script_from_selected_structure(cx);
                            })),
                    )
                    .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .child(
                                    Button::new("struct-create-script-rs")
                                        .label("Criar Script (Rust)")
                                        .primary()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.create_and_associate_script_for_selected_structure(
                                                ScriptLanguage::Rust,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new("struct-create-script-c")
                                        .label("Criar Script (C)")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.create_and_associate_script_for_selected_structure(
                                                ScriptLanguage::C,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                        .when(!available_scripts.is_empty(), |container| {
                            container
                                .child(Label::new("Ou associar existente:").text_xs())
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_1()
                                        .children(available_scripts.into_iter().enumerate().map(
                                            |(idx, script_name)| {
                                                let label = script_name.clone();
                                                Button::new(("struct-assoc-script", idx))
                                                    .label(label)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.associate_script_to_selected_structure(
                                                            script_name.clone(),
                                                            cx,
                                                        );
                                                    }))
                                            },
                                        )),
                                )
                        })
                        .into_any_element()
                })
        })
}

fn render_procedural_structure_properties(
    app: &VoxModStudioApp,
    structure: &ProceduralStructureAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let associated_handler = if structure.handler.trim().is_empty() {
        None
    } else {
        Some(structure.handler.clone())
    };
    let script_exists = associated_handler
        .as_deref()
        .and_then(|handler| app.find_script_index_by_handler(handler))
        .is_some();
    let available_scripts: Vec<String> = app
        .project
        .scripts
        .iter()
        .map(|script| script.name.clone())
        .collect();
    let palette_entries: Vec<(String, String)> = structure
        .palette
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let param_entries: Vec<(String, f32)> = structure
        .params
        .iter()
        .map(|(k, &v)| (k.clone(), v))
        .collect();

    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(Label::new("Estrutura Dinamica (Procedural)").text_sm())
        .child(Label::new("Nome da Estrutura").text_xs())
        .child(Input::new(&app.structure_name_input))
        .child(Label::new("Max Extents (X:1..32, Y:1..64, Z:1..32)").text_xs())
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("X").text_xs())
                        .child(Input::new(&app.struct_size_x_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("Y").text_xs())
                        .child(Input::new(&app.struct_size_y_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("Z").text_xs())
                        .child(Input::new(&app.struct_size_z_input)),
                ),
        )
        .child(Label::new("Anchor Offset (X, Y, Z)").text_xs())
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("AX").text_xs())
                        .child(Input::new(&app.struct_anchor_x_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("AY").text_xs())
                        .child(Input::new(&app.struct_anchor_y_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(76.0))
                        .child(Label::new("AZ").text_xs())
                        .child(Input::new(&app.struct_anchor_z_input)),
                ),
        )
        .child(
            Checkbox::new("proc-random-yaw")
                .label("Rotacao Aleatoria (random_yaw)")
                .checked(structure.random_yaw)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if let SelectedStructureKind::Procedural(idx) = this.selected_structure {
                        if let Some(p) = this.project.procedural_structures.get_mut(idx) {
                            p.random_yaw = *checked;
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                })),
        )
        .child(Label::new("Eventos da Estrutura").text_sm())
        .children(STRUCTURE_EVENTS.iter().enumerate().map(|(eidx, &ev_name)| {
            let enabled = structure.events.iter().any(|e| e == ev_name);
            Checkbox::new(("proc-ev", eidx))
                .label(ev_name)
                .checked(enabled)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    if let SelectedStructureKind::Procedural(idx) = this.selected_structure {
                        if let Some(p) = this.project.procedural_structures.get_mut(idx) {
                            if *checked {
                                if !p.events.iter().any(|e| e == ev_name) {
                                    p.events.push(ev_name.to_string());
                                }
                                if ev_name == "on_tick" && p.tick_interval_ms == 0 {
                                    p.tick_interval_ms = this.sim_tick_period_ms.max(50);
                                }
                            } else {
                                p.events.retain(|e| e != ev_name);
                            }
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    }
                }))
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pt_2()
                .child(
                    Label::new(match &associated_handler {
                        Some(name) => format!("Script associado: {}", name),
                        None => "Script associado: Nenhum".to_string(),
                    })
                    .text_xs(),
                )
                .child(if associated_handler.is_some() {
                    let mut row = div().flex().flex_wrap().gap_1();
                    if script_exists {
                        row = row.child(
                            Button::new("proc-open-script")
                                .label("Abrir Script")
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_script_for_selected_structure(window, cx);
                                })),
                        );
                    } else {
                        row = row
                            .child(
                                Button::new("proc-create-missing-rs")
                                    .label("Criar Script (Rust)")
                                    .primary()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_and_associate_script_for_selected_structure(
                                            ScriptLanguage::Rust,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("proc-create-missing-c")
                                    .label("Criar Script (C)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_and_associate_script_for_selected_structure(
                                            ScriptLanguage::C,
                                            window,
                                            cx,
                                        );
                                    })),
                            );
                    }
                    row.child(
                        Button::new("proc-disassociate-script")
                            .label("Desassociar")
                            .danger()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.disassociate_script_from_selected_structure(cx);
                            })),
                    )
                    .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_1()
                                .child(
                                    Button::new("proc-create-script-rs")
                                        .label("Criar Script (Rust)")
                                        .primary()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.create_and_associate_script_for_selected_structure(
                                                ScriptLanguage::Rust,
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new("proc-create-script-c")
                                        .label("Criar Script (C)")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.create_and_associate_script_for_selected_structure(
                                                ScriptLanguage::C,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                        .when(!available_scripts.is_empty(), |container| {
                            container
                                .child(Label::new("Ou associar existente:").text_xs())
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_1()
                                        .children(available_scripts.into_iter().enumerate().map(
                                            |(idx, script_name)| {
                                                let label = script_name.clone();
                                                Button::new(("proc-assoc-script", idx))
                                                    .label(label)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.associate_script_to_selected_structure(
                                                            script_name.clone(),
                                                            cx,
                                                        );
                                                    }))
                                            },
                                        )),
                                )
                        })
                        .into_any_element()
                }),
        )
        .child(Label::new("Paleta (chave -> bloco)").text_sm())
        .children(palette_entries.into_iter().enumerate().map(|(idx, (k, v))| {
            let key_del = k.clone();
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(Label::new(format!("{} -> {}", k, v)).text_xs())
                .child(
                    Button::new(("proc-pal-del", idx))
                        .label("X")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let SelectedStructureKind::Procedural(pidx) = this.selected_structure
                            {
                                if let Some(p) = this.project.procedural_structures.get_mut(pidx) {
                                    p.palette.remove(&key_del);
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            }
                        })),
                )
        }))
        .child(
            div()
                .flex()
                .gap_1()
                .child(div().flex_1().child(Input::new(&app.proc_palette_key_input)))
                .child(div().flex_1().child(Input::new(&app.proc_palette_block_input)))
                .child(
                    Button::new("proc-pal-add")
                        .label("+")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let key = this.proc_palette_key_input.read(cx).value().trim().to_string();
                            let blk = this.proc_palette_block_input.read(cx).value().trim().to_string();
                            if !key.is_empty() && !blk.is_empty() {
                                if let SelectedStructureKind::Procedural(pidx) =
                                    this.selected_structure
                                {
                                    if let Some(p) = this.project.procedural_structures.get_mut(pidx)
                                    {
                                        p.palette.insert(key, blk);
                                        this.mark_project_dirty();
                                        cx.notify();
                                    }
                                }
                            }
                        })),
                ),
        )
        .child(Label::new("Parametros (chave -> float)").text_sm())
        .children(param_entries.into_iter().enumerate().map(|(idx, (k, v))| {
            let key_del = k.clone();
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(Label::new(format!("{} = {:.2}", k, v)).text_xs())
                .child(
                    Button::new(("proc-param-del", idx))
                        .label("X")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let SelectedStructureKind::Procedural(pidx) = this.selected_structure
                            {
                                if let Some(p) = this.project.procedural_structures.get_mut(pidx) {
                                    p.params.remove(&key_del);
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            }
                        })),
                )
        }))
        .child(
            div()
                .flex()
                .gap_1()
                .child(div().flex_1().child(Input::new(&app.proc_param_key_input)))
                .child(div().w(px(72.0)).child(Input::new(&app.proc_param_value_input)))
                .child(
                    Button::new("proc-param-add")
                        .label("+")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let key = this.proc_param_key_input.read(cx).value().trim().to_string();
                            let raw_val = this.proc_param_value_input.read(cx).value().trim().to_string();
                            if !key.is_empty() {
                                if let Ok(val) = raw_val.parse::<f32>() {
                                    if let SelectedStructureKind::Procedural(pidx) =
                                        this.selected_structure
                                    {
                                        if let Some(p) =
                                            this.project.procedural_structures.get_mut(pidx)
                                        {
                                            p.params.insert(key, val);
                                            this.mark_project_dirty();
                                            cx.notify();
                                        }
                                    }
                                }
                            }
                        })),
                ),
        )
}

fn pick_voxel_at_point(
    app: &VoxModStudioApp,
    position: Point<Pixels>,
) -> Option<crate::voxel_picker::VoxelPickHit> {
    let bounds = app.structure_viewport_bounds;
    let width: f32 = bounds.size.width.into();
    let height: f32 = bounds.size.height.into();
    if width <= 1.0 || height <= 1.0 {
        return None;
    }
    let local_x: f32 = (position.x - bounds.origin.x).into();
    let local_y: f32 = (position.y - bounds.origin.y).into();
    if local_x < 0.0 || local_y < 0.0 || local_x > width || local_y > height {
        return None;
    }
    let ndc_x = (local_x / width) * 2.0 - 1.0;
    let ndc_y = 1.0 - (local_y / height) * 2.0;
    let (ray_origin, ray_dir) = app
        .structure_camera
        .screen_ray(ndc_x, ndc_y, width / height);
    let structure = app.active_structure_canvas()?;
    let work_plane_y = app.active_slice_y.unwrap_or(0) as i32;
    raycast_structure(
        structure,
        ray_origin,
        ray_dir,
        app.active_slice_y,
        work_plane_y,
    )
}

fn handle_structure_left_click(app: &mut VoxModStudioApp, position: Point<Pixels>) {
    let Some(hit) = pick_voxel_at_point(app, position) else {
        return;
    };
    app.hover_hit = Some(hit);

    match app.active_tool {
        VoxelTool::Eyedropper => {
            if let Some(s) = app
                .project
                .static_structures
                .get(app.selected_structure_index)
            {
                if let Some(blk) = s.get(hit.voxel[0], hit.voxel[1], hit.voxel[2]) {
                    app.brush_block = Some(blk.to_string());
                    app.status_message = format!("Conta-gotas: '{}'", blk);
                }
            }
        }
        VoxelTool::BoxFill | VoxelTool::BoxErase => {
            if let Some(start) = app.box_start.take() {
                let value = if app.active_tool == VoxelTool::BoxFill {
                    app.brush_block.as_deref()
                } else {
                    None
                };
                if let Some(s) = app
                    .project
                    .static_structures
                    .get_mut(app.selected_structure_index)
                {
                    let snapshot = s.voxels.clone();
                    if apply_box(s, start, hit.voxel, value, app.mirror_x, app.mirror_z) {
                        app.structure_history.push(snapshot);
                        app.mark_project_dirty();
                        app.structure_preview_dirty = true;
                        app.thumbnails_dirty = true;
                    }
                }
            } else {
                app.box_start = Some(hit.voxel);
                app.structure_preview_dirty = true;
            }
        }
        tool => {
            let brush = app.brush_block.clone();
            if let Some(s) = app
                .project
                .static_structures
                .get_mut(app.selected_structure_index)
            {
                let snapshot = s.voxels.clone();
                if apply_tool_at(
                    s,
                    tool,
                    hit,
                    brush.as_deref(),
                    app.mirror_x,
                    app.mirror_z,
                ) {
                    app.structure_history.push(snapshot);
                    app.mark_project_dirty();
                    app.structure_preview_dirty = true;
                    app.thumbnails_dirty = true;
                }
            }
        }
    }
}
