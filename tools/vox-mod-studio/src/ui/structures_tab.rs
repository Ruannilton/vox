use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::gl_renderer::OrbitCamera;
use crate::model::{
    ProceduralStructureAsset, STRUCTURE_EVENTS, ScriptLanguage, StaticStructureAsset,
    StructureSerializationMode,
};
use crate::item_folders::FolderCollection;
use crate::ui::folder_list::{folder_actions, foldered_entries};
use crate::ui::app_shell::{
    ActivePopover, DragMode, ListCollectionKind, ListContextMenu, SelectedStructureKind,
    VoxModStudioApp,
};
use crate::ui::audio_sections::render_structure_audio_section;
use crate::ui::component_attachments::{AttachmentTarget, render_component_attachments_section};
use crate::ui::event_bindings::{EventBindingTarget, render_event_bindings_section};
use crate::ui::controls::{
    ListPanelRow, render_bottom_dock, render_icon_button, render_inspector_section,
    render_foldered_list_panel, render_segmented, render_vertical_resize_handle, render_workspace_toolbar,
};
use crate::ui::theme::{
    RADIUS_CONTROL, RADIUS_PANEL, SPACE_1, SPACE_2, SPACE_3, TOOLBAR_HEIGHT, studio_accent,
    studio_border, studio_danger, studio_field, studio_muted, studio_on_accent, studio_raised,
    studio_raised_hover, studio_selection_bg, studio_surface, studio_swatch_border, studio_text,
};
use crate::ui::wfc_inspector::{render_wfc_inspector, render_wfc_transport_bar};
use crate::voxel_picker::{VoxelTool, apply_box, apply_tool_at, raycast_structure};

const MAX_CAMERA_DISTANCE: f32 = 320.0;

pub fn render_structures_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    let selected_kind = app.selected_structure;
    let struct_filter = app
        .structure_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();
    let block_filter = app
        .structure_block_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();

    let static_len = app.project.static_structures.len();
    let wfc_start = static_len + app.project.procedural_structures.len();
    let total_count = wfc_start + app.project.wfc_structures.len();
    let mut rows: Vec<ListPanelRow> = Vec::with_capacity(total_count);
    for (idx, st) in app.project.static_structures.iter().enumerate() {
        if struct_filter.is_empty() || st.name.to_lowercase().contains(&struct_filter) {
            rows.push(ListPanelRow {
                index: idx,
                label: st.name.clone(),
                badge: Some("EST".to_string()),
                thumbnail: None,
                swatch: None,
                selected: selected_kind == SelectedStructureKind::Static(idx),
            });
        }
    }
    for (idx, proc_st) in app.project.procedural_structures.iter().enumerate() {
        if struct_filter.is_empty() || proc_st.name.to_lowercase().contains(&struct_filter) {
            rows.push(ListPanelRow {
                index: static_len + idx,
                label: proc_st.name.clone(),
                badge: Some("DIN".to_string()),
                thumbnail: None,
                swatch: None,
                selected: selected_kind == SelectedStructureKind::Procedural(idx),
            });
        }
    }
    for (idx, area) in app.project.wfc_structures.iter().enumerate() {
        if struct_filter.is_empty() || area.name.to_lowercase().contains(&struct_filter) {
            rows.push(ListPanelRow {
                index: wfc_start + idx,
                label: area.name.clone(),
                badge: Some("WFC".to_string()),
                thumbnail: None,
                swatch: None,
                selected: selected_kind == SelectedStructureKind::Wfc(idx),
            });
        }
    }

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
        SelectedStructureKind::Procedural(_) | SelectedStructureKind::Wfc(_) => None,
    };
    let current_procedural = match selected_kind {
        SelectedStructureKind::Procedural(idx) => {
            app.project.procedural_structures.get(idx).cloned()
        }
        SelectedStructureKind::Static(_) | SelectedStructureKind::Wfc(_) => None,
    };
    let current_wfc = app.selected_wfc_structure().cloned();
    let is_wfc = current_wfc.is_some();
    let dock_shows_palette = !is_wfc && app.structures_dock_tab == 0;
    let preview_title = current_static
        .as_ref()
        .map(|s| format!("Preview: {}", s.name))
        .or_else(|| {
            current_procedural
                .as_ref()
                .map(|p| format!("Preview: {}", p.name))
        })
        .or_else(|| {
            current_wfc
                .as_ref()
                .map(|area| format!("Preview: {}", area.name))
        })
        .unwrap_or_else(|| "Preview".to_string());

    let preview_img = app.structure_viewport_cache.image();
    let slice_label = match app.active_slice_y {
        Some(y) => format!("Fatia Y: {}", y),
        None => "Fatia Y: Todas".to_string(),
    };
    let sim_logs_text = if app.sim_event_logs.is_empty() {
        "Logs de simulação: nenhum evento executado.".to_string()
    } else {
        app.sim_event_logs.join("\n")
    };

    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let dock_collapsed = app.layout_prefs.dock_collapsed;

    let toolbar = render_workspace_toolbar(
        div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .gap(px(SPACE_2))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(studio_text())
                    .child(preview_title),
            )
            .child(div().flex_1())
            .child(render_segmented(
                "struct-preview-terrain",
                &[("flat", "Plano"), ("slope", "Encosta")],
                usize::from(app.structure_preview_slope),
                |this: &mut VoxModStudioApp, idx, _, cx| {
                    this.structure_preview_slope = idx == 1;
                    this.structure_preview_dirty = true;
                    cx.notify();
                },
                cx,
            ))
            .child(render_icon_button(
                "struct-undo",
                IconName::Undo,
                "Desfazer (Ctrl+Z)",
                false,
                false,
                |this, _, cx| {
                    if let SelectedStructureKind::Static(idx) = this.selected_structure
                        && let Some(st) = this.project.static_structures.get_mut(idx)
                        && this.structure_history.undo(&mut st.voxels)
                    {
                        this.mark_project_dirty();
                        this.structure_preview_dirty = true;
                        cx.notify();
                    }
                },
                cx,
            ))
            .child(render_icon_button(
                "struct-redo",
                IconName::Redo,
                "Refazer (Ctrl+Shift+Z)",
                false,
                false,
                |this, _, cx| {
                    if let SelectedStructureKind::Static(idx) = this.selected_structure
                        && let Some(st) = this.project.static_structures.get_mut(idx)
                        && this.structure_history.redo(&mut st.voxels)
                    {
                        this.mark_project_dirty();
                        this.structure_preview_dirty = true;
                        cx.notify();
                    }
                },
                cx,
            ))
            .child(
                Button::new("struct-slice-y")
                    .label(slice_label)
                    .h(px(28.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let max_y = match this.selected_structure {
                            SelectedStructureKind::Static(idx) => this
                                .project
                                .static_structures
                                .get(idx)
                                .map(|s| s.size[1])
                                .unwrap_or(1),
                            SelectedStructureKind::Procedural(idx) => this
                                .project
                                .procedural_structures
                                .get(idx)
                                .map(|p| p.max_extents[1])
                                .unwrap_or(1),
                            SelectedStructureKind::Wfc(_) => {
                                this.sim_canvas.as_ref().map_or(1, |canvas| canvas.size[1])
                            }
                        };
                        this.active_slice_y = match this.active_slice_y {
                            None => Some(0),
                            Some(y) if y + 1 < max_y => Some(y + 1),
                            Some(_) => None,
                        };
                        this.structure_preview_dirty = true;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("struct-reset-cam")
                    .label("Reset câmera")
                    .h(px(28.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let size = match this.selected_structure {
                            SelectedStructureKind::Static(idx) => this
                                .project
                                .static_structures
                                .get(idx)
                                .map(|s| s.size)
                                .unwrap_or([8, 8, 8]),
                            SelectedStructureKind::Procedural(idx) => this
                                .project
                                .procedural_structures
                                .get(idx)
                                .map(|p| p.max_extents)
                                .unwrap_or([8, 8, 8]),
                            SelectedStructureKind::Wfc(_) => this
                                .sim_canvas
                                .as_ref()
                                .map_or([8, 8, 8], |canvas| canvas.size),
                        };
                        this.structure_camera = OrbitCamera::for_structure(size);
                        this.structure_preview_dirty = true;
                        cx.notify();
                    })),
            ),
    );

    let tool_rail = div()
        .id("struct-tool-rail")
        .absolute()
        .top(px(SPACE_2))
        .left(px(SPACE_2))
        .flex()
        .flex_col()
        .p(px(SPACE_1))
        .gap(px(SPACE_1))
        .rounded(px(RADIUS_PANEL))
        .bg(studio_surface())
        .border_1()
        .border_color(studio_border())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .child(render_icon_button(
            "tool-attach",
            IconName::Plus,
            "Adicionar voxel (1)",
            app.active_tool == VoxelTool::Attach,
            false,
            |this, _, cx| {
                this.active_tool = VoxelTool::Attach;
                cx.notify();
            },
            cx,
        ))
        .child(render_icon_button(
            "tool-paint",
            IconName::Paintbrush,
            "Pintar voxel (2)",
            app.active_tool == VoxelTool::Paint,
            false,
            |this, _, cx| {
                this.active_tool = VoxelTool::Paint;
                cx.notify();
            },
            cx,
        ))
        .child(render_icon_button(
            "tool-erase",
            IconName::Eraser,
            "Apagar voxel (3)",
            app.active_tool == VoxelTool::Erase,
            false,
            |this, _, cx| {
                this.active_tool = VoxelTool::Erase;
                cx.notify();
            },
            cx,
        ))
        .child(render_icon_button(
            "tool-boxf",
            IconName::Box,
            "Preencher caixa (4)",
            app.active_tool == VoxelTool::BoxFill,
            false,
            |this, _, cx| {
                this.active_tool = VoxelTool::BoxFill;
                cx.notify();
            },
            cx,
        ))
        .child(render_icon_button(
            "tool-boxe",
            IconName::Square,
            "Apagar caixa (5)",
            app.active_tool == VoxelTool::BoxErase,
            false,
            |this, _, cx| {
                this.active_tool = VoxelTool::BoxErase;
                cx.notify();
            },
            cx,
        ))
        .child(render_icon_button(
            "tool-eye",
            IconName::Pipette,
            "Conta-gotas (6)",
            app.active_tool == VoxelTool::Eyedropper,
            false,
            |this, _, cx| {
                this.active_tool = VoxelTool::Eyedropper;
                cx.notify();
            },
            cx,
        ))
        .child(div().h(px(1.0)).w_full().bg(studio_border()))
        .child(
            Button::new("tool-mx")
                .label("X")
                .tooltip("Espelhar eixo X (X)")
                .w(px(28.0))
                .h(px(28.0))
                .when(app.mirror_x, |b| {
                    b.bg(studio_accent()).text_color(studio_on_accent())
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.mirror_x = !this.mirror_x;
                    cx.notify();
                })),
        )
        .child(
            Button::new("tool-mz")
                .label("Z")
                .tooltip("Espelhar eixo Z (Z)")
                .w(px(28.0))
                .h(px(28.0))
                .when(app.mirror_z, |b| {
                    b.bg(studio_accent()).text_color(studio_on_accent())
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.mirror_z = !this.mirror_z;
                    cx.notify();
                })),
        );

    let script_transport_bar = div()
        .flex()
        .flex_row()
        .items_center()
        .h(px(TOOLBAR_HEIGHT))
        .flex_none()
        .px(px(SPACE_2))
        .gap(px(SPACE_2))
        .bg(studio_surface())
        .border_t_1()
        .border_color(studio_border())
        .child(
            Button::new("sim-on-generate")
                .label("on_generate")
                .h(px(28.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.trigger_sim_on_generate(cx);
                })),
        )
        .child(
            Button::new("sim-seed-reroll")
                .label(format!("Seed: {}", app.sim_seed))
                .h(px(28.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sim_seed = this.sim_seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    this.trigger_sim_on_generate(cx);
                })),
        )
        .child(
            Button::new("sim-on-load")
                .label("on_spawn")
                .h(px(28.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.trigger_sim_on_load(cx);
                })),
        )
        .child(div().w(px(1.0)).h(px(20.0)).bg(studio_border()))
        .child(render_icon_button(
            "sim-play",
            IconName::Play,
            "Iniciar ticks",
            app.sim_tick_playing,
            false,
            |this, window, cx| this.sim_play_ticks(window, cx),
            cx,
        ))
        .child(render_icon_button(
            "sim-pause",
            IconName::Pause,
            "Pausar ticks",
            false,
            false,
            |this, _, cx| this.sim_pause_ticks(cx),
            cx,
        ))
        .child(render_icon_button(
            "sim-stop-restart",
            IconName::Square,
            "Parar e reiniciar simulação",
            false,
            false,
            |this, _, cx| this.sim_stop_restart(cx),
            cx,
        ))
        .child(div().text_xs().text_color(studio_muted()).child("Tick (ms)"))
        .child(
            div()
                .w(px(64.0))
                .font_family(mono.clone())
                .child(Input::new(&app.sim_tick_period_input)),
        )
        .child(
            div()
                .text_xs()
                .font_family(mono.clone())
                .text_color(studio_muted())
                .child(format!("T:{}", app.sim_tick_count)),
        )
        .child(div().flex_1())
        .when(app.gameplay_mode, |el| {
            let brush_label = app.brush_block.as_deref().unwrap_or("ar");
            el.child(
                div()
                    .text_xs()
                    .text_color(studio_muted())
                    .child(format!("Pincel: {} · ESC sai", brush_label)),
            )
        })
        .child({
            let mut btn = Button::new("sim-toggle-gameplay")
                .label(if app.gameplay_mode {
                    "Sair Gameplay (ESC)"
                } else {
                    "Gameplay"
                })
                .h(px(28.0))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_gameplay_mode(window, cx);
                }));
            if app.gameplay_mode {
                btn = btn.bg(studio_danger()).text_color(studio_on_accent());
            }
            btn
        });

    let transport_bar = if is_wfc {
        render_wfc_transport_bar(app, mono.clone(), cx).into_any_element()
    } else {
        script_transport_bar.into_any_element()
    };

    let dock_header_controls = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .gap(px(SPACE_2))
        .when(!is_wfc, |el| {
            el.child(render_segmented(
                "struct-dock-tab",
                &[("pal", "Paleta de Blocos"), ("log", "Logs de Simulação")],
                app.structures_dock_tab,
                |this: &mut VoxModStudioApp, idx, _, cx| {
                    this.structures_dock_tab = idx;
                    cx.notify();
                },
                cx,
            ))
        })
        .child(div().flex_1())
        .when(dock_shows_palette, |el| {
            el.child(
                div()
                    .w(px(180.0))
                    .h(px(28.0))
                    .bg(studio_field())
                    .rounded(px(RADIUS_CONTROL))
                    .child(
                        Input::new(&app.structure_block_filter_input),
                    ),
            )
        });

    let dock_body = if dock_shows_palette {
        div()
            .id("struct-palette-scroll")
            .flex()
            .flex_wrap()
            .flex_1()
            .gap(px(SPACE_2))
            .overflow_y_scroll()
            .children(block_palette.into_iter().map(|(name, color, thumb)| {
                let is_active = app.brush_block.as_deref() == Some(name.as_str());
                let swatch = Hsla::from(Rgba {
                    r: color[0],
                    g: color[1],
                    b: color[2],
                    a: 1.0,
                });
                let name_for_click = name.clone();
                let mut item = div()
                    .id(SharedString::from(format!("pal-blk-{}", name)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(28.0))
                    .px(px(SPACE_2))
                    .gap(px(SPACE_2))
                    .rounded(px(RADIUS_CONTROL))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.brush_block = Some(name_for_click.clone());
                        cx.notify();
                    }));

                if is_active {
                    item = item
                        .bg(studio_selection_bg())
                        .border_1()
                        .border_color(studio_accent());
                } else {
                    item = item
                        .bg(studio_raised())
                        .hover(|s| s.bg(studio_raised_hover()));
                }

                if let Some(img_arc) = thumb {
                    item = item.child(img(img_arc).w(px(20.0)).h(px(20.0)).rounded(px(2.0)));
                } else {
                    item = item.child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(px(2.0))
                            .bg(swatch)
                            .border_1()
                            .border_color(studio_swatch_border()),
                    );
                }
                item.child(div().text_xs().text_color(studio_text()).child(name))
            }))
            .into_any_element()
    } else {
        div()
            .id("sim-log-scroll")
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
                    .child(sim_logs_text),
            )
            .into_any_element()
    };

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
                .child(render_foldered_list_panel(
                    "structures",
                    "Estruturas",
                    total_count,
                    "Nova estrutura",
                    &app.structure_filter_input,
                    "Nenhuma estrutura corresponde.",
                    foldered_entries(
                        app,
                        FolderCollection::Structures,
                        rows,
                        !struct_filter.is_empty(),
                    ),
                    !struct_filter.is_empty(),
                    |this, _, cx| {
                        this.list_context_menu = None;
                        this.active_popover = Some(ActivePopover::AddStructureMenu {
                            pos: gpui_kit::point(
                                px(this.layout_prefs.nav_width.clamp(160.0, 280.0) - 20.0),
                                px(80.0),
                            ),
                        });
                        cx.notify();
                    },
                    |this, idx, window, cx| this.select_structure_at(idx, window, cx),
                    |this, idx, pos, _, cx| {
                        this.active_popover = None;
                        this.list_context_menu = Some(ListContextMenu {
                            kind: ListCollectionKind::Structures,
                            index: idx,
                            pos,
                        });
                        cx.notify();
                    },
                    folder_actions(FolderCollection::Structures),
                    cx,
                )),
        )
        .child(render_vertical_resize_handle(
            "structures-nav-resize",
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
                        .id("structure-gl-viewport")
                        .relative()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .items_center()
                        .justify_center()
                        .bg(studio_field())
                        .overflow_hidden()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                if event.modifiers.alt {
                                    this.drag_mode = DragMode::OrbitStructure;
                                    this.last_pointer_pos = Some(event.position);
                                } else {
                                    handle_structure_viewport_click(
                                        this,
                                        event.position,
                                        MouseButton::Left,
                                        cx,
                                    );
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, event: &MouseDownEvent, _, _| {
                                if this.gameplay_mode {
                                    this.gameplay_right_press_pos = Some(event.position);
                                }
                                this.drag_mode = DragMode::OrbitStructure;
                                this.last_pointer_pos = Some(event.position);
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(|this, event: &MouseDownEvent, _, _| {
                                this.drag_mode = DragMode::PanStructure;
                                this.last_pointer_pos = Some(event.position);
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                            if let Some(prev) = this.last_pointer_pos {
                                let dx = f32::from(event.position.x - prev.x);
                                let dy = f32::from(event.position.y - prev.y);
                                if this.drag_mode == DragMode::OrbitStructure {
                                    this.structure_camera.yaw += dx * 0.01;
                                    this.structure_camera.pitch =
                                        (this.structure_camera.pitch + dy * 0.01).clamp(-1.45, 1.45);
                                    this.last_pointer_pos = Some(event.position);
                                    this.structure_preview_dirty = true;
                                    cx.notify();
                                } else if this.drag_mode == DragMode::PanStructure {
                                    let right = this.structure_camera.yaw.cos();
                                    let forward = this.structure_camera.yaw.sin();
                                    let scale = this.structure_camera.distance * 0.0025;
                                    this.structure_camera.target.x -=
                                        (dx * right - dy * forward) * scale;
                                    this.structure_camera.target.y += dy * scale;
                                    this.last_pointer_pos = Some(event.position);
                                    this.structure_preview_dirty = true;
                                    cx.notify();
                                }
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, _| {
                                if this.drag_mode == DragMode::OrbitStructure {
                                    this.drag_mode = DragMode::None;
                                    this.last_pointer_pos = None;
                                }
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Right,
                            cx.listener(|this, event: &MouseUpEvent, _, cx| {
                                if this.gameplay_mode
                                    && let Some(press_pos) = this.gameplay_right_press_pos.take()
                                {
                                    let dist = ((f32::from(event.position.x - press_pos.x)).powi(2)
                                        + (f32::from(event.position.y - press_pos.y)).powi(2))
                                    .sqrt();
                                    if dist < 5.0 {
                                        handle_structure_viewport_click(
                                            this,
                                            event.position,
                                            MouseButton::Right,
                                            cx,
                                        );
                                    }
                                }
                                if this.drag_mode == DragMode::OrbitStructure {
                                    this.drag_mode = DragMode::None;
                                    this.last_pointer_pos = None;
                                }
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Middle,
                            cx.listener(|this, _, _, _| {
                                if this.drag_mode == DragMode::PanStructure {
                                    this.drag_mode = DragMode::None;
                                    this.last_pointer_pos = None;
                                }
                            }),
                        )
                        .on_scroll(cx.listener(
                            |this, event: &ScrollEvent, _, cx| {
                                let delta_y = match event.delta {
                                    ScrollDelta::Lines(p) => p.y,
                                    ScrollDelta::Pixels(p) => f32::from(p.y) / 24.0,
                                };
                                if this.gameplay_mode {
                                    this.gameplay_cycle_brush(
                                        if delta_y > 0.0 { -1 } else { 1 },
                                        cx,
                                    );
                                } else {
                                    this.structure_camera.distance =
                                        (this.structure_camera.distance - delta_y * 1.2)
                                            .clamp(2.5, MAX_CAMERA_DISTANCE);
                                    this.structure_preview_dirty = true;
                                }
                                cx.notify();
                            },
                        ))
                        .child(
                            canvas(
                                |bounds, _, _| bounds,
                                {
                                    let entity = cx.entity().clone();
                                    move |bounds, _, _, cx| {
                                        entity.update(cx, |this, _| {
                                            this.structure_viewport_bounds = bounds;
                                        });
                                    }
                                },
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .when_some(preview_img, |el, img_arc| {
                            el.child(img(img_arc).max_w_full().max_h_full())
                        })
                        .when(!is_wfc, |el| el.child(tool_rail)),
                )
                .child(transport_bar)
                .child(render_bottom_dock(
                    "structures-dock",
                    if is_wfc { "Logs" } else { "Ferramentas & Logs" },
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
        let inspector_content = if let Some(st) = current_static {
            render_static_inspector(app, &st, mono, cx).into_any_element()
        } else if let Some(proc_st) = current_procedural {
            render_procedural_inspector(app, &proc_st, mono, cx).into_any_element()
        } else if let Some(area) = current_wfc {
            render_wfc_inspector(app, &area, mono, cx).into_any_element()
        } else {
            div().into_any_element()
        };

        root = root
            .child(render_vertical_resize_handle(
                "structures-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("struct-props-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .child(inspector_content),
            );
    }

    root
}

fn render_static_inspector(
    app: &mut VoxModStudioApp,
    st: &StaticStructureAsset,
    mono: SharedString,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let voxel_count = st.voxels.iter().filter(|v| v.is_some()).count();
    let dims_collapsed = app.is_section_collapsed("struct-dims");
    let events_collapsed = app.is_section_collapsed("struct-events");
    let script_collapsed = app.is_section_collapsed("struct-script");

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
                        .child(Input::new(&app.structure_name_input)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child(format!("Voxels sólidos: {}", voxel_count)),
                ),
        )
        .child(render_inspector_section(
            "struct-dims",
            "Dimensões e Âncora",
            dims_collapsed,
            |this, _, cx| this.toggle_section("struct-dims", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child("Dimensões (X:1..32, Y:1..64, Z:1..32)"),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(SPACE_1))
                        .font_family(mono.clone())
                        .child(div().flex_1().child(Input::new(&app.struct_size_x_input)))
                        .child(div().flex_1().child(Input::new(&app.struct_size_y_input)))
                        .child(div().flex_1().child(Input::new(&app.struct_size_z_input))),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child("Anchor Offset (X, Y, Z)"),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(SPACE_1))
                        .font_family(mono.clone())
                        .child(div().flex_1().child(Input::new(&app.struct_anchor_x_input)))
                        .child(div().flex_1().child(Input::new(&app.struct_anchor_y_input)))
                        .child(div().flex_1().child(Input::new(&app.struct_anchor_z_input))),
                )
                .child(
                    Checkbox::new("struct-ryaw")
                        .label("Rotação Aleatória (random_yaw)")
                        .checked(st.random_yaw)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            if let SelectedStructureKind::Static(idx) = this.selected_structure
                                && let Some(s) = this.project.static_structures.get_mut(idx)
                            {
                                s.random_yaw = *checked;
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Button::new("struct-ser-mode")
                        .label(match st.serialization_mode {
                            StructureSerializationMode::LayersY => "Formato: layers_y",
                            StructureSerializationMode::Voxels => "Formato: voxels[]",
                        })
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let SelectedStructureKind::Static(idx) = this.selected_structure
                                && let Some(s) = this.project.static_structures.get_mut(idx)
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
                ),
            cx,
        ))
        .child(render_terrain_adaptation_section(app, mono.clone(), true, false, cx))
        .child(render_inspector_section(
            "struct-events",
            "Eventos",
            events_collapsed,
            |this, _, cx| this.toggle_section("struct-events", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_1))
                .children(STRUCTURE_EVENTS.iter().map(|ev| {
                    let ev_name = ev.to_string();
                    let checked = st.events.contains(&ev_name);
                    Checkbox::new(SharedString::from(format!("struct-ev-{}", ev_name)))
                        .label(ev_name.clone())
                        .checked(checked)
                        .on_click(cx.listener(move |this, is_checked: &bool, _, cx| {
                            if let SelectedStructureKind::Static(idx) = this.selected_structure
                                && let Some(s) = this.project.static_structures.get_mut(idx)
                            {
                                if *is_checked {
                                    if !s.events.contains(&ev_name) {
                                        s.events.push(ev_name.clone());
                                    }
                                } else {
                                    s.events.retain(|x| x != &ev_name);
                                }
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        }))
                })),
            cx,
        ))
        .child(render_inspector_section(
            "struct-script",
            "Comportamento (ECS)",
            script_collapsed,
            |this, _, cx| this.toggle_section("struct-script", cx),
            {
                let matching_ecs = app
                    .project
                    .ecs_scripts
                    .iter()
                    .find(|script| script.name == st.name);
                let ecs_label = match matching_ecs {
                    Some(script) => format!("ecs/{}.{}", script.name, script.language.extension()),
                    None => "(nenhum módulo ECS)".to_string(),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_2))
                    .child(
                        div()
                            .text_xs()
                            .text_color(studio_muted())
                            .child(ecs_label),
                    )
                    .child(
                        Button::new("struct-create-ecs-rs")
                            .label("Abrir na aba ECS")
                            .h(px(28.0))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_or_create_ecs_script_for_selected_structure(
                                    ScriptLanguage::Rust,
                                    window,
                                    cx,
                                );
                            })),
                    )
            },
            cx,
        ))
        .child(render_structure_audio_section(app, cx))
        .child(render_component_attachments_section(
            app,
            AttachmentTarget::StaticStructure(app.selected_structure_index),
            cx,
        ))
        .child(render_event_bindings_section(
            app,
            EventBindingTarget::StaticStructure(app.selected_structure_index),
            cx,
        ))
}

fn render_procedural_inspector(
    app: &mut VoxModStudioApp,
    proc_st: &ProceduralStructureAsset,
    mono: SharedString,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let dims_collapsed = app.is_section_collapsed("proc-dims");
    let params_collapsed = app.is_section_collapsed("proc-params");
    let ecs_collapsed = app.is_section_collapsed("proc-ecs");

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
                        .text_xs()
                        .text_color(studio_muted())
                        .child("Estrutura Dinâmica (Procedural)"),
                )
                .child(Input::new(&app.structure_name_input))
                .child(
                    div()
                        .text_xs()
                        .font_family(mono.clone())
                        .text_color(studio_muted())
                        .child(format!("Handler: {}", proc_st.handler)),
                ),
        )
        .child(render_inspector_section(
            "proc-dims",
            "Dimensões e Âncora",
            dims_collapsed,
            |this, _, cx| this.toggle_section("proc-dims", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(
                    Checkbox::new("proc-ryaw")
                        .label("Rotação Aleatória (random_yaw)")
                        .checked(proc_st.random_yaw)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            if let SelectedStructureKind::Procedural(idx) = this.selected_structure
                                && let Some(p) = this.project.procedural_structures.get_mut(idx)
                            {
                                p.random_yaw = *checked;
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                ),
            cx,
        ))
        .child(render_inspector_section(
            "proc-params",
            "Parâmetros (chave -> float)",
            params_collapsed,
            |this, _, cx| this.toggle_section("proc-params", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_1))
                .children(proc_st.params.iter().map(|(k, v)| {
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .text_xs()
                        .child(div().text_color(studio_text()).child(k.clone()))
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_color(studio_muted())
                                .child(format!("{:.3}", v)),
                        )
                })),
            cx,
        ))
        .child(render_terrain_adaptation_section(app, mono.clone(), true, false, cx))
        .child(render_inspector_section(
            "proc-ecs",
            "Comportamento (ECS)",
            ecs_collapsed,
            |this, _, cx| this.toggle_section("proc-ecs", cx),
            {
                let matching_ecs = app
                    .project
                    .ecs_scripts
                    .iter()
                    .find(|script| script.name == proc_st.name);
                let ecs_label = match matching_ecs {
                    Some(script) => format!("ecs/{}.{}", script.name, script.language.extension()),
                    None => "(nenhum módulo ECS)".to_string(),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_2))
                    .child(
                        div()
                            .text_xs()
                            .text_color(studio_muted())
                            .child(ecs_label),
                    )
                    .child(
                        Button::new("proc-create-ecs-rs")
                            .label("Abrir na aba ECS")
                            .h(px(28.0))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_or_create_ecs_script_for_selected_structure(
                                    ScriptLanguage::Rust,
                                    window,
                                    cx,
                                );
                            })),
                    )
            },
            cx,
        ))
        .when_some(
            match app.selected_structure {
                SelectedStructureKind::Procedural(idx) => Some(idx),
                SelectedStructureKind::Static(_) | SelectedStructureKind::Wfc(_) => None,
            },
            |el, idx| {
                el.child(render_structure_audio_section(app, cx))
                .child(render_component_attachments_section(
                    app,
                    AttachmentTarget::ProceduralStructure(idx),
                    cx,
                ))
                .child(render_event_bindings_section(
                    app,
                    EventBindingTarget::ProceduralStructure(idx),
                    cx,
                ))
            },
        )
}

fn handle_structure_viewport_click(
    app: &mut VoxModStudioApp,
    position: Point<Pixels>,
    button: MouseButton,
    cx: &mut Context<VoxModStudioApp>,
) {
    let SelectedStructureKind::Static(idx) = app.selected_structure else {
        return;
    };
    let bounds = app.structure_viewport_bounds;
    let w = f32::from(bounds.size.width).max(1.0);
    let h = f32::from(bounds.size.height).max(1.0);
    let local_x = f32::from(position.x - bounds.origin.x);
    let local_y = f32::from(position.y - bounds.origin.y);
    let ndc_x = (local_x / w) * 2.0 - 1.0;
    let ndc_y = 1.0 - (local_y / h) * 2.0;
    let aspect = (w / h).max(0.01);
    let (ray_origin, ray_dir) = app.structure_camera.screen_ray(ndc_x, ndc_y, aspect);
    let Some(st) = app.project.static_structures.get(idx).cloned() else {
        return;
    };
    let work_plane_y = app.active_slice_y.unwrap_or(0) as i32;
    let Some(hit) = raycast_structure(&st, ray_origin, ray_dir, app.active_slice_y, work_plane_y)
    else {
        app.box_start = None;
        return;
    };

    if button == MouseButton::Right && app.gameplay_mode {
        if let Some(st_mut) = app.project.static_structures.get_mut(idx) {
            app.structure_history.push(st_mut.voxels.clone());
            let changed = apply_tool_at(
                st_mut,
                VoxelTool::Attach,
                hit,
                app.brush_block.as_deref(),
                app.mirror_x,
                app.mirror_z,
            );
            if changed {
                app.mark_project_dirty();
                app.structure_preview_dirty = true;
                cx.notify();
            }
        }
        return;
    }

    if app.active_tool == VoxelTool::Eyedropper {
        if let Some(sampled) = st.get(hit.voxel[0], hit.voxel[1], hit.voxel[2]) {
            app.brush_block = Some(sampled.to_string());
            app.status_message = format!("Pincel selecionado: {}", sampled);
            cx.notify();
        }
        return;
    }

    if matches!(app.active_tool, VoxelTool::BoxFill | VoxelTool::BoxErase) {
        if let Some(start) = app.box_start.take() {
            let end = hit.voxel;
            if let Some(st_mut) = app.project.static_structures.get_mut(idx) {
                app.structure_history.push(st_mut.voxels.clone());
                let fill = if app.active_tool == VoxelTool::BoxFill {
                    app.brush_block.as_deref()
                } else {
                    None
                };
                if apply_box(st_mut, start, end, fill, app.mirror_x, app.mirror_z) {
                    app.mark_project_dirty();
                    app.structure_preview_dirty = true;
                    cx.notify();
                }
            }
        } else {
            app.box_start = Some(hit.voxel);
            app.status_message = format!(
                "Canto inicial da caixa: [{}, {}, {}]",
                hit.voxel[0], hit.voxel[1], hit.voxel[2]
            );
            cx.notify();
        }
        return;
    }

    if let Some(st_mut) = app.project.static_structures.get_mut(idx) {
        app.structure_history.push(st_mut.voxels.clone());
        if apply_tool_at(
            st_mut,
            app.active_tool,
            hit,
            app.brush_block.as_deref(),
            app.mirror_x,
            app.mirror_z,
        ) {
            app.mark_project_dirty();
            app.structure_preview_dirty = true;
            cx.notify();
        }
    }
}

fn input_row_roads(
    label: &'static str,
    input: &Entity<InputState>,
    mono: SharedString,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_2))
        .child(div().flex_1().text_xs().text_color(studio_muted()).child(label))
        .child(
            div()
                .w(px(72.0))
                .font_family(mono)
                .child(Input::new(input)),
        )
}

pub(crate) fn render_terrain_adaptation_section(
    app: &mut VoxModStudioApp,
    mono: SharedString,
    show_carve_air: bool,
    show_roads: bool,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    use vox_vpack::terrain_fit::{RoadExitDirection, StructureRoadSpec, TerrainFitMode};

    let collapsed = app.is_section_collapsed("struct-terrain-fit");
    let (carve_air, weathering, terrain_fit, roads) = match app.selected_structure {
        SelectedStructureKind::Static(idx) => app
            .project
            .static_structures
            .get(idx)
            .map(|s| (s.carve_air, s.weathering, s.terrain_fit.clone(), s.roads.clone()))
            .unwrap_or((false, false, None, None)),
        SelectedStructureKind::Procedural(idx) => app
            .project
            .procedural_structures
            .get(idx)
            .map(|p| (p.carve_air, p.weathering, p.terrain_fit.clone(), p.roads.clone()))
            .unwrap_or((false, false, None, None)),
        SelectedStructureKind::Wfc(idx) => app
            .project
            .wfc_structures
            .get(idx)
            .map(|w| (w.rules.carve_air, w.weathering, w.terrain_fit.clone(), w.roads.clone()))
            .unwrap_or((false, false, None, None)),
    };

    let fit = terrain_fit.unwrap_or_default();
    let mode_index = match fit.mode {
        TerrainFitMode::None => 0,
        TerrainFitMode::Foundation => 1,
        TerrainFitMode::Level => 2,
    };
    let road_spec = roads.unwrap_or_default();

    let mut content = div()
        .flex()
        .flex_col()
        .gap(px(SPACE_2))
        .child(div().text_xs().text_color(studio_muted()).child("Modo"))
        .child(render_segmented(
            "struct-fit-mode",
            &[
                ("none", "Nenhum"),
                ("foundation", "Fundação"),
                ("level", "Nivelar"),
            ],
            mode_index,
            |this: &mut VoxModStudioApp, idx, _, cx| {
                let next_mode = match idx {
                    1 => TerrainFitMode::Foundation,
                    2 => TerrainFitMode::Level,
                    _ => TerrainFitMode::None,
                };
                match this.selected_structure {
                    SelectedStructureKind::Static(i) => {
                        if let Some(s) = this.project.static_structures.get_mut(i) {
                            let mut spec = s.terrain_fit.clone().unwrap_or_default();
                            spec.mode = next_mode;
                            s.terrain_fit = (next_mode != TerrainFitMode::None).then_some(spec);
                        }
                    }
                    SelectedStructureKind::Procedural(i) => {
                        if let Some(p) = this.project.procedural_structures.get_mut(i) {
                            let mut spec = p.terrain_fit.clone().unwrap_or_default();
                            spec.mode = next_mode;
                            p.terrain_fit = (next_mode != TerrainFitMode::None).then_some(spec);
                        }
                    }
                    SelectedStructureKind::Wfc(i) => {
                        if let Some(w) = this.project.wfc_structures.get_mut(i) {
                            let mut spec = w.terrain_fit.clone().unwrap_or_default();
                            spec.mode = next_mode;
                            w.terrain_fit = (next_mode != TerrainFitMode::None).then_some(spec);
                        }
                    }
                }
                this.mark_project_dirty();
                this.structure_preview_dirty = true;
                cx.notify();
            },
            cx,
        ));

    if fit.mode != TerrainFitMode::None {
        let input_row = |label: &'static str, input: &Entity<InputState>| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(SPACE_2))
                .child(div().flex_1().text_xs().text_color(studio_muted()).child(label))
                .child(
                    div()
                        .w(px(72.0))
                        .font_family(mono.clone())
                        .child(Input::new(input)),
                )
        };
        content = content
            .child(input_row("Preenchimento máx.", &app.struct_fit_inputs[0]))
            .when(fit.mode == TerrainFitMode::Level, |el| {
                el.child(input_row("Corte máx.", &app.struct_fit_inputs[1]))
            })
            .child(input_row("Margem", &app.struct_fit_inputs[2]));
        let foundation_label = fit
            .foundation_block
            .clone()
            .unwrap_or_else(|| "Padrão (bioma)".to_string());
        content = content.child(
            div()
                .text_xs()
                .text_color(studio_muted())
                .child(format!("Bloco de fundação: {}", foundation_label)),
        );
    }

    if show_carve_air {
        content = content.child(
            Checkbox::new("struct-carve-air")
                .label("Escavar ar interno (carve_air)")
                .checked(carve_air)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    match this.selected_structure {
                        SelectedStructureKind::Static(i) => {
                            if let Some(s) = this.project.static_structures.get_mut(i) {
                                s.carve_air = *checked;
                            }
                        }
                        SelectedStructureKind::Procedural(i) => {
                            if let Some(p) = this.project.procedural_structures.get_mut(i) {
                                p.carve_air = *checked;
                            }
                        }
                        SelectedStructureKind::Wfc(_) => {}
                    }
                    this.mark_project_dirty();
                    cx.notify();
                })),
        );
    }

    content = content.child(
        Checkbox::new("struct-weathering")
            .label("Envelhecimento / ruína (weathering)")
            .checked(weathering)
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                match this.selected_structure {
                    SelectedStructureKind::Static(i) => {
                        if let Some(s) = this.project.static_structures.get_mut(i) {
                            s.weathering = *checked;
                        }
                    }
                    SelectedStructureKind::Procedural(i) => {
                        if let Some(p) = this.project.procedural_structures.get_mut(i) {
                            p.weathering = *checked;
                        }
                    }
                    SelectedStructureKind::Wfc(i) => {
                        if let Some(w) = this.project.wfc_structures.get_mut(i) {
                            w.weathering = *checked;
                        }
                    }
                }
                this.mark_project_dirty();
                cx.notify();
            })),
    );

    if show_roads {
        content = content.child(
            Checkbox::new("struct-roads-enabled")
                .label("Conectar estradas")
                .checked(road_spec.enabled)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if let SelectedStructureKind::Wfc(i) = this.selected_structure
                        && let Some(w) = this.project.wfc_structures.get_mut(i)
                    {
                        let mut spec = w.roads.clone().unwrap_or_default();
                        spec.enabled = *checked;
                        w.roads = (*checked || !spec.exits.is_empty()).then_some(spec);
                        this.mark_project_dirty();
                        cx.notify();
                    }
                })),
        );
        if road_spec.enabled {
            let exits_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(SPACE_2))
                .children(
                    [
                        ("road-exit-n", "Norte", RoadExitDirection::North),
                        ("road-exit-s", "Sul", RoadExitDirection::South),
                        ("road-exit-e", "Leste", RoadExitDirection::East),
                        ("road-exit-w", "Oeste", RoadExitDirection::West),
                    ]
                    .into_iter()
                    .map(|(id, label, dir)| {
                        let is_set = road_spec.exits.contains(&dir);
                        Checkbox::new(id)
                            .label(label)
                            .checked(is_set)
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                if let SelectedStructureKind::Wfc(i) = this.selected_structure
                                    && let Some(w) = this.project.wfc_structures.get_mut(i)
                                {
                                    let mut spec = w
                                        .roads
                                        .clone()
                                        .unwrap_or_else(StructureRoadSpec::default);
                                    if *checked && !spec.exits.contains(&dir) {
                                        spec.exits.push(dir);
                                    } else if !*checked {
                                        spec.exits.retain(|&e| e != dir);
                                    }
                                    w.roads = Some(spec);
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            }))
                    }),
                );
            content = content
                .child(exits_row)
                .child(input_row_roads("Largura", &app.struct_fit_inputs[3], mono.clone()))
                .child(input_row_roads("Inclinação máx.", &app.struct_fit_inputs[4], mono));
        }
    }

    render_inspector_section(
        "struct-terrain-fit",
        "Adaptação ao Terreno",
        collapsed,
        |this, _, cx| this.toggle_section("struct-terrain-fit", cx),
        content,
        cx,
    )
}
