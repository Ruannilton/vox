use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use vox_vpack::bbmodel::{ParsedRigDocument, parse_bbmodel_json, parse_rig_json};

use crate::gl_renderer::OrbitCamera;
use crate::io::import_bbmodel_file;
use crate::model::ModProject;
use crate::ui::app_shell::{DragMode, ListCollectionKind, ListContextMenu, VoxModStudioApp};
use crate::ui::controls::{
    ListPanelRow, render_bottom_dock, render_inspector_section, render_list_panel,
    render_segmented, render_vertical_resize_handle, render_workspace_toolbar,
};
use crate::ui::theme::{
    SPACE_1, SPACE_2, studio_muted, studio_surface, studio_text,
};

pub(crate) fn sorted_mob_keys(project: &ModProject) -> Vec<String> {
    project.mob_definitions.keys().cloned().collect()
}

pub(crate) fn parse_mob_rig_for_key(
    project: &ModProject,
    mob_key: &str,
) -> (Option<ParsedRigDocument>, [f32; 3], String) {
    let mut half_extents = [0.45f32, 0.55f32, 0.45f32];
    let mut rig_name = String::new();
    if let Some(raw_json) = project.mob_definitions.get(mob_key)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(raw_json)
    {
        if let Some(rig) = value.get("rig").and_then(serde_json::Value::as_str) {
            rig_name = rig.to_string();
        }
        if let Some(arr) = value
            .get("half_extents")
            .and_then(serde_json::Value::as_array)
            && arr.len() >= 3
        {
            half_extents = [
                arr[0].as_f64().unwrap_or(0.45) as f32,
                arr[1].as_f64().unwrap_or(0.55) as f32,
                arr[2].as_f64().unwrap_or(0.45) as f32,
            ];
        }
    }
    let short_rig = rig_name
        .split(':')
        .next_back()
        .unwrap_or(&rig_name);
    let doc = if let Some(rig_json) = project.mob_rigs.get(short_rig) {
        parse_rig_json(rig_json).ok()
    } else if let Some(bb_json) = project.blockbench_models.get(short_rig) {
        parse_bbmodel_json(bb_json).ok()
    } else {
        None
    };
    (doc, half_extents, rig_name)
}

pub fn render_mobs_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let mob_keys = sorted_mob_keys(&app.project);
    let selected_idx = app
        .selected_mob_index
        .min(mob_keys.len().saturating_sub(1));
    let selected_key = mob_keys.get(selected_idx).cloned();
    let filter = app
        .mob_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();

    let mob_rows: Vec<ListPanelRow> = mob_keys
        .iter()
        .enumerate()
        .filter(|(_, key)| filter.is_empty() || key.to_lowercase().contains(&filter))
        .map(|(idx, key)| ListPanelRow {
            index: idx,
            label: key.clone(),
            badge: None,
            thumbnail: None,
            swatch: None,
            selected: idx == selected_idx,
        })
        .collect();

    let preview_img = app.mob_viewport_cache.image();
    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let dock_collapsed = app.layout_prefs.dock_collapsed;

    let (parsed_doc, _, rig_name) = selected_key
        .as_deref()
        .map(|key| parse_mob_rig_for_key(&app.project, key))
        .unwrap_or((None, [0.45, 0.55, 0.45], String::new()));

    let preview_title = selected_key
        .as_ref()
        .map(|k| format!("Preview: {k}"))
        .unwrap_or_else(|| "Mobs".to_string());

    let dock_summary = if let Some(doc) = &parsed_doc {
        format!(
            "{} ossos · {} cuboides · {} slots stop-motion · {} animações · {} texturas",
            doc.bones.len(),
            doc.cuboids.len(),
            doc.stop_motion_slots.len(),
            doc.animation_count,
            doc.textures.len()
        )
    } else {
        "Nenhum rig ou modelo vinculado".to_string()
    };

    let dock_body = div()
        .id("mobs-bones-scroll")
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(SPACE_1))
        .overflow_y_scroll()
        .when_some(parsed_doc.as_ref(), |el, doc| {
            let bones = doc.bones.clone();
            let textures = doc.textures.clone();
            el.children(bones.iter().enumerate().map(|(idx, bone)| {
                let parent_label = if bone.parent_index >= 0 {
                    bones
                        .get(bone.parent_index as usize)
                        .map(|p| p.name.as_str())
                        .unwrap_or("?")
                } else {
                    "raiz"
                };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(SPACE_2))
                    .text_xs()
                    .child(
                        div()
                            .text_color(studio_text())
                            .child(format!("[{idx}] {} ← {parent_label}", bone.name)),
                    )
                    .child(
                        div()
                            .text_color(studio_muted())
                            .child(format!(
                                "({:.2}, {:.2}, {:.2})",
                                bone.rest_translation[0],
                                bone.rest_translation[1],
                                bone.rest_translation[2]
                            )),
                    )
            }))
            .when(!textures.is_empty(), |el| {
                el.child(
                    div()
                        .pt(px(SPACE_2))
                        .px(px(SPACE_2))
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(studio_text())
                        .child("Texturas embutidas"),
                )
                .children(textures.into_iter().map(|tex| {
                    div()
                        .px(px(SPACE_2))
                        .text_xs()
                        .text_color(studio_muted())
                        .child(format!("{} — {}×{}", tex.name, tex.width, tex.height))
                }))
            })
        });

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
                    "mobs",
                    "Mobs",
                    mob_keys.len(),
                    "Novo mob",
                    &app.mob_filter_input,
                    "Nenhum mob corresponde.",
                    mob_rows,
                    !filter.is_empty(),
                    |this, window, cx| {
                        let mut index = this.project.mob_definitions.len() + 1;
                        let mut key = format!("mob_{index}");
                        while this.project.mob_definitions.contains_key(&key) {
                            index += 1;
                            key = format!("mob_{index}");
                        }
                        let default_rig = this
                            .project
                            .blockbench_models
                            .keys()
                            .next()
                            .or_else(|| this.project.mob_rigs.keys().next())
                            .cloned()
                            .unwrap_or_default();
                        let json = serde_json::json!({
                            "name": key,
                            "rig": default_rig,
                            "half_extents": [0.45, 0.55, 0.45],
                            "walk_speed": 2.8,
                            "flee_speed": 5.2,
                            "max_step_up": 1,
                            "edible_tags": ["edible_grass"]
                        });
                        this.project.mob_definitions.insert(
                            key.clone(),
                            serde_json::to_string_pretty(&json).unwrap_or_default(),
                        );
                        let keys = sorted_mob_keys(&this.project);
                        this.selected_mob_index =
                            keys.iter().position(|k| k == &key).unwrap_or(0);
                        this.mark_project_dirty();
                        this.mob_preview_dirty = true;
                        this.sync_mob_controls(window, cx);
                        cx.notify();
                    },
                    |this, idx, window, cx| {
                        this.selected_mob_index = idx;
                        this.mob_preview_dirty = true;
                        this.sync_mob_controls(window, cx);
                        cx.notify();
                    },
                    |this, idx, pos, _, cx| {
                        this.selected_mob_index = idx;
                        this.active_popover = None;
                        this.list_context_menu = Some(ListContextMenu {
                            kind: ListCollectionKind::Mobs,
                            index: idx,
                            pos,
                        });
                        cx.notify();
                    },
                    cx,
                )),
        )
        .child(render_vertical_resize_handle(
            "mobs-nav-resize",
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
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(studio_text())
                                .child(preview_title),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(SPACE_2))
                                .child(render_segmented(
                                    "mob-view-mode",
                                    &[
                                        ("model", "Modelo"),
                                        ("skeleton", "Esqueleto"),
                                        ("aabb", "AABB"),
                                    ],
                                    app.mob_view_mode,
                                    |this, idx, _, cx| {
                                        this.mob_view_mode = idx;
                                        this.mob_preview_dirty = true;
                                        cx.notify();
                                    },
                                    cx,
                                ))
                                .child(
                                    Button::new("mob-import-bbmodel")
                                        .label("Importar .bbmodel…")
                                        .h(px(28.0))
                                        .on_click(cx.listener(|_, _, window, cx| {
                                            cx.spawn_in(window, async move |this, cx| {
                                                if let Some(handle) = rfd::AsyncFileDialog::new()
                                                    .add_filter("Blockbench", &["bbmodel"])
                                                    .pick_file()
                                                    .await
                                                {
                                                    let path = handle.path().to_path_buf();
                                                    let _ = this.update_in(cx, |this, window, cx| {
                                                        match import_bbmodel_file(&path) {
                                                            Ok((stem, raw_json)) => {
                                                                this.project
                                                                    .blockbench_models
                                                                    .insert(stem.clone(), raw_json);
                                                                let keys =
                                                                    sorted_mob_keys(&this.project);
                                                                if keys.is_empty() {
                                                                    let default_mob = serde_json::json!({
                                                                        "name": stem,
                                                                        "rig": stem,
                                                                        "half_extents": [0.45, 0.55, 0.45],
                                                                        "walk_speed": 2.8,
                                                                        "flee_speed": 5.2,
                                                                        "max_step_up": 1,
                                                                        "edible_tags": ["edible_grass"]
                                                                    });
                                                                    this.project
                                                                        .mob_definitions
                                                                        .insert(
                                                                            stem.clone(),
                                                                            serde_json::to_string_pretty(&default_mob)
                                                                                .unwrap_or_default(),
                                                                        );
                                                                    this.selected_mob_index = 0;
                                                                } else {
                                                                    let rig_stem = stem.clone();
                                                                    this.update_selected_mob_json(
                                                                        |map| {
                                                                            map.insert(
                                                                                "rig".to_string(),
                                                                                serde_json::json!(rig_stem),
                                                                            );
                                                                        },
                                                                    );
                                                                }
                                                                this.refresh_mob_rig_select_items(
                                                                    window, cx,
                                                                );
                                                                this.mark_project_dirty();
                                                                this.mob_preview_dirty = true;
                                                                this.status_message = format!(
                                                                    "Modelo Blockbench '{}' importado",
                                                                    stem
                                                                );
                                                            }
                                                            Err(err) => {
                                                                this.status_message = format!(
                                                                    "Erro ao importar .bbmodel: {err}"
                                                                );
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                }
                                            })
                                            .detach();
                                        })),
                                )
                                .child(
                                    Button::new("mob-reset-cam")
                                        .label("Reset câmera")
                                        .h(px(28.0))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.mob_camera = OrbitCamera::for_mob();
                                            this.mob_preview_dirty = true;
                                            cx.notify();
                                        })),
                                ),
                        ),
                ))
                .child(
                    div()
                        .id("mob-gl-viewport")
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .items_center()
                        .justify_center()
                        .bg(crate::ui::theme::studio_field())
                        .overflow_hidden()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, _, _| {
                                this.drag_mode = DragMode::OrbitMob;
                                this.last_pointer_pos = Some(event.position);
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                            if this.drag_mode == DragMode::OrbitMob
                                && let Some(prev) = this.last_pointer_pos
                            {
                                let dx = f32::from(event.position.x - prev.x);
                                let dy = f32::from(event.position.y - prev.y);
                                this.mob_camera.yaw += dx * 0.01;
                                this.mob_camera.pitch =
                                    (this.mob_camera.pitch + dy * 0.01).clamp(-1.45, 1.45);
                                this.last_pointer_pos = Some(event.position);
                                this.mob_preview_dirty = true;
                                cx.notify();
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, _| {
                                if this.drag_mode == DragMode::OrbitMob {
                                    this.drag_mode = DragMode::None;
                                    this.last_pointer_pos = None;
                                }
                            }),
                        )
                        .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                            let delta_y = match event.delta {
                                ScrollDelta::Lines(p) => p.y,
                                ScrollDelta::Pixels(p) => f32::from(p.y) / 24.0,
                            };
                            this.mob_camera.distance =
                                (this.mob_camera.distance - delta_y * 0.35).clamp(1.2, 16.0);
                            this.mob_preview_dirty = true;
                            cx.notify();
                        }))
                        .when_some(preview_img, |el, img_arc| {
                            el.child(img(img_arc).max_w_full().max_h_full())
                        }),
                )
                .child(render_bottom_dock(
                    "mobs-bones",
                    "Ossos & Peças",
                    dock_height,
                    dock_collapsed,
                    div().text_xs().text_color(studio_muted()).child(dock_summary),
                    dock_body,
                    |this, start_y, _, _| this.start_dock_resize(start_y),
                    |this, _, cx| this.toggle_dock_collapsed(cx),
                    cx,
                )),
        );

    if !inspector_collapsed {
        let format_badge = parsed_doc
            .as_ref()
            .map(|d| d.source_format.as_str())
            .unwrap_or("sem rig");
        let id_collapsed = app.is_section_collapsed("mob-identity");
        let phys_collapsed = app.is_section_collapsed("mob-physics");
        let ai_collapsed = app.is_section_collapsed("mob-ai");

        root = root
            .child(render_vertical_resize_handle(
                "mobs-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("mob-inspector-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .child(render_inspector_section(
                        "mob-identity",
                        "Identidade & Modelo",
                        id_collapsed,
                        |this, _, cx| this.toggle_section("mob-identity", cx),
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_2))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(SPACE_1))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(studio_muted())
                                            .child("Modelo / Rig"),
                                    )
                                    .child(
                                        Select::new(&app.mob_rig_select)
                                            .placeholder("Selecionar rig ou .bbmodel…"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(studio_muted())
                                    .child(format!("Formato: {format_badge} ({rig_name})")),
                            ),
                        cx,
                    ))
                    .child(render_inspector_section(
                        "mob-physics",
                        "Física & Colisão",
                        phys_collapsed,
                        |this, _, cx| this.toggle_section("mob-physics", cx),
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_2))
                            .child(labeled_input(
                                "Meia-extensão (X, Y, Z)",
                                &app.mob_extents_input,
                            ))
                            .child(labeled_input("Degrau máximo", &app.mob_step_up_input)),
                        cx,
                    ))
                    .child(render_inspector_section(
                        "mob-ai",
                        "IA & Dieta",
                        ai_collapsed,
                        |this, _, cx| this.toggle_section("mob-ai", cx),
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_2))
                            .child(labeled_input(
                                "Velocidade andando",
                                &app.mob_walk_speed_input,
                            ))
                            .child(labeled_input(
                                "Velocidade fugindo",
                                &app.mob_flee_speed_input,
                            ))
                            .child(labeled_input(
                                "Tags comestíveis",
                                &app.mob_edible_tags_input,
                            )),
                        cx,
                    )),
            );
    }

    root
}

fn labeled_input(
    label: &'static str,
    input: &Entity<gpui_kit::component::input::InputState>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(SPACE_1))
        .child(div().text_xs().text_color(studio_muted()).child(label))
        .child(Input::new(input))
}
