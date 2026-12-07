use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::label::Label;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use crate::gl_renderer::OrbitCamera;
use crate::model::{STRUCTURE_EVENTS, StaticStructureAsset, StructureSerializationMode};
use crate::ui::app_shell::{DragMode, VoxModStudioApp};
use crate::voxel_picker::{VoxelTool, apply_box, apply_tool_at, raycast_structure};

pub fn render_structures_tab(
    app: &mut VoxModStudioApp,
    _window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let selected_idx = app
        .selected_structure_index
        .min(app.project.static_structures.len().saturating_sub(1));
    let structure_names: Vec<String> = app
        .project
        .static_structures
        .iter()
        .map(|s| s.name.clone())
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
    let current_structure = app.project.static_structures.get(selected_idx).cloned();
    let preview_img = app.structure_viewport_cache.image();
    let active_tool = app.active_tool;
    let active_brush = app.brush_block.clone();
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
                .child(Label::new("Estruturas Estaticas").text_sm())
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(
                            Button::new("struct-add")
                                .primary()
                                .label("+ Nova")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let name = format!(
                                        "estrutura_{}",
                                        this.project.static_structures.len() + 1
                                    );
                                    let created =
                                        StaticStructureAsset::default_new(name, [5, 5, 5]);
                                    this.structure_camera = OrbitCamera::for_structure(created.size);
                                    this.project.static_structures.push(created);
                                    this.selected_structure_index =
                                        this.project.static_structures.len() - 1;
                                    this.structure_history.clear();
                                    this.mark_project_dirty();
                                    this.structure_preview_dirty = true;
                                    this.thumbnails_dirty = true;
                                    this.sync_inputs(window, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("struct-del")
                                .label("X")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.project.static_structures.len() > 1
                                        && this.selected_structure_index
                                            < this.project.static_structures.len()
                                    {
                                        this.project
                                            .static_structures
                                            .remove(this.selected_structure_index);
                                        this.selected_structure_index = this
                                            .selected_structure_index
                                            .min(this.project.static_structures.len().saturating_sub(1));
                                        this.structure_history.clear();
                                        this.mark_project_dirty();
                                        this.structure_preview_dirty = true;
                                        this.thumbnails_dirty = true;
                                        this.sync_inputs(window, cx);
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(structure_names.into_iter().enumerate().map(|(idx, name)| {
                            let btn = Button::new(("struct-item", idx)).label(name);
                            let btn = if idx == selected_idx {
                                btn.primary()
                            } else {
                                btn
                            };
                            btn.on_click(cx.listener(move |this, _, window, cx| {
                                this.selected_structure_index = idx;
                                if let Some(s) = this.project.static_structures.get(idx) {
                                    this.structure_camera = OrbitCamera::for_structure(s.size);
                                }
                                this.structure_history.clear();
                                this.active_slice_y = None;
                                this.hover_hit = None;
                                this.box_start = None;
                                this.structure_preview_dirty = true;
                                this.sync_inputs(window, cx);
                                cx.notify();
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
                    Label::new(
                        "Clique Esq = aplicar ferramenta | Arraste Dir = orbitar | Shift+Dir = pan | Scroll = zoom",
                    )
                    .text_xs(),
                )
                .child(
                    div()
                        .id("structure-gl-viewport")
                        .w(px(640.0))
                        .h(px(500.0))
                        .rounded_sm()
                        .overflow_hidden()
                        .border_1()
                        .border_color(theme.border)
                        .bg(rgb(0x181a22))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                handle_structure_left_click(this, event.position);
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, event: &MouseDownEvent, _, _| {
                                this.drag_mode = if event.modifiers.shift {
                                    DragMode::PanStructure
                                } else {
                                    DragMode::OrbitStructure
                                };
                                this.last_pointer_pos = Some(event.position);
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Right,
                            cx.listener(|this, _, _, _| {
                                this.drag_mode = DragMode::None;
                                this.last_pointer_pos = None;
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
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
                            this.structure_camera.zoom(delta_y);
                            this.structure_preview_dirty = true;
                            cx.notify();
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
                        .children(preview_img.map(|image| img(image).size_full())),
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
                .child(render_structure_properties(
                    app,
                    current_structure.as_ref(),
                    cx,
                )),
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
    let structure = app
        .project
        .static_structures
        .get(app.selected_structure_index)?;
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
