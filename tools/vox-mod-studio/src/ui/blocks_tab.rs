use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::color_picker::ColorPicker;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use vox_vpack::texture_animation::TextureReference;

use crate::atmosphere_model::{BiomeTintKind, BlockBiomeTintSpec};
use crate::gl_renderer::OrbitCamera;
use crate::io::{import_magicavoxel_vox, import_texture_png};
use crate::model::{
    BlockAsset, BlockExplosiveSpec, BlockFuelSpec, BlockLightSpec, BlockMeshSpec,
    BlockRandomTickerSpec, BlockTextureSpec, LightKind, format_mtth_preview,
};
use crate::item_folders::FolderCollection;
use crate::ui::folder_list::{folder_actions, foldered_entries};
use crate::ui::app_shell::{
    ActivePopover, DragMode, ListCollectionKind, ListContextMenu, VoxModStudioApp,
};
use crate::ui::audio_sections::render_block_audio_section;
use crate::ui::component_attachments::{AttachmentTarget, render_component_attachments_section};
use crate::ui::event_bindings::{EventBindingTarget, render_event_bindings_section};
use crate::ui::controls::{
    ListPanelRow, render_bottom_dock, render_color_field, render_inspector_section,
    render_foldered_list_panel, render_searchable_select, render_segmented, render_vertical_resize_handle,
    render_workspace_toolbar,
};
use crate::ui::texture_animation_form::render_texture_animation_section;
use crate::ui::theme::{
    RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, studio_accent, studio_border, studio_danger,
    studio_field, studio_muted, studio_raised, studio_raised_hover, studio_selection_bg,
    studio_surface, studio_text,
};

pub fn render_blocks_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    app.keep_texture_animation_preview_running(window, cx);
    let selected_idx = app
        .selected_block_index
        .min(app.project.blocks.len().saturating_sub(1));
    let block_filter = app
        .block_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();
    let texture_filter = app
        .texture_filter_input
        .read(cx)
        .value()
        .to_string()
        .to_lowercase();

    let block_rows: Vec<ListPanelRow> = app
        .project
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| block_filter.is_empty() || b.name.to_lowercase().contains(&block_filter))
        .map(|(i, b)| ListPanelRow {
            index: i,
            label: b.name.clone(),
            badge: None,
            thumbnail: app.block_icons.get(&b.name).cloned(),
            swatch: None,
            selected: i == selected_idx,
        })
        .collect();

    let filtered_textures: Vec<(String, Option<std::sync::Arc<RenderImage>>)> = app
        .project
        .textures
        .keys()
        .chain(app.project.dependency_assets.textures.keys())
        .filter(|name| texture_filter.is_empty() || name.to_lowercase().contains(&texture_filter))
        .map(|name| (name.clone(), app.texture_thumbnails.get(name).cloned()))
        .collect();

    let current_block = app.project.blocks.get(selected_idx).cloned();
    let preview_img = app.block_viewport_cache.image();
    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let dock_collapsed = app.layout_prefs.dock_collapsed;

    let preview_title = current_block
        .as_ref()
        .map(|b| format!("Preview: {}", b.name))
        .unwrap_or_else(|| "Preview".to_string());

    let tex_mode_index = match current_block.as_ref().map(|b| &b.texture) {
        Some(BlockTextureSpec::All(_)) | None => 0,
        Some(BlockTextureSpec::TopSidesBottom { .. }) => 1,
        Some(BlockTextureSpec::SixFaces { .. }) => 2,
    };

    let active_tex_name = current_block
        .as_ref()
        .map(|b| active_slot_texture(&b.texture, app.active_texture_slot).name.clone())
        .unwrap_or_default();

    let dock_header_controls = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .gap(px(SPACE_2))
        .child(render_segmented(
            "blk-tex-mode",
            &[
                ("all", "Todas"),
                ("tsb", "Topo/Lados/Base"),
                ("faces", "6 faces"),
            ],
            tex_mode_index,
            move |this, idx, window, cx| {
                let block_idx = this
                    .selected_block_index
                    .min(this.project.blocks.len().saturating_sub(1));
                if let Some(blk) = this.project.blocks.get_mut(block_idx) {
                    let base = active_slot_texture(&blk.texture, this.active_texture_slot).clone();
                    blk.texture = match idx {
                        0 => BlockTextureSpec::All(base),
                        1 => BlockTextureSpec::TopSidesBottom {
                            top: base.clone(),
                            sides: base.clone(),
                            bottom: base,
                        },
                        _ => BlockTextureSpec::SixFaces {
                            top: base.clone(),
                            bottom: base.clone(),
                            front: base.clone(),
                            back: base.clone(),
                            left: base.clone(),
                            right: base,
                        },
                    };
                    this.active_texture_slot = 0;
                    this.sync_texture_animation_controls(window, cx);
                    this.mark_project_dirty();
                    this.block_preview_dirty = true;
                    this.thumbnails_dirty = true;
                    cx.notify();
                }
            },
            cx,
        ))
        .when(tex_mode_index > 0, |el| {
            let slot_count = if tex_mode_index == 1 { 3 } else { 6 };
            let slot_labels = if tex_mode_index == 1 {
                ["Topo", "Lados", "Base"].as_slice()
            } else {
                ["Topo", "Base", "Frente", "Trás", "Esquerda", "Direita"].as_slice()
            };
            let current_slot = app.active_texture_slot.min(slot_count - 1);
            let slot_label = format!("{}: {}", slot_labels[current_slot], active_tex_name);
            el.child(
                Button::new("blk-face-slot-cycle")
                    .label(slot_label)
                    .h(px(28.0))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.active_texture_slot = (this.active_texture_slot + 1) % slot_count;
                        this.sync_texture_animation_controls(window, cx);
                        cx.notify();
                    })),
            )
        })
        .child(div().flex_1())
        .child(
            div()
                .w(px(180.0))
                .h(px(28.0))
                .bg(studio_field())
                .rounded(px(RADIUS_CONTROL))
                .child(Input::new(&app.texture_filter_input)),
        )
        .child(
            Button::new("blk-import-png")
                .label("Importar PNG…")
                .h(px(28.0))
                .on_click(cx.listener(|_, _, window, cx| {
                    cx.spawn_in(window, async move |this, cx| {
                        if let Some(handle) = rfd::AsyncFileDialog::new()
                            .add_filter("PNG", &["png"])
                            .pick_file()
                            .await
                        {
                            let path = handle.path().to_path_buf();
                            let _ = this.update_in(cx, |this, _, cx| {
                                match import_texture_png(&path, None) {
                                    Ok(asset) => {
                                        let tex_name = asset.logical_name.clone();
                                        this.project.textures.insert(tex_name.clone(), asset);
                                        this.mark_project_dirty();
                                        this.thumbnails_dirty = true;
                                        this.block_preview_dirty = true;
                                        this.status_message =
                                            format!("Textura '{}' importada", tex_name);
                                    }
                                    Err(err) => {
                                        this.status_message =
                                            format!("Erro ao importar PNG: {err}");
                                    }
                                }
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                })),
        );

    let dock_body = div()
        .id("textures-gallery-scroll")
        .flex()
        .flex_wrap()
        .flex_1()
        .gap(px(SPACE_2))
        .overflow_y_scroll()
        .children(filtered_textures.into_iter().map(|(tex_name, thumb)| {
            let is_active = tex_name == active_tex_name;
            let tex_for_click = tex_name.clone();
            let mut card = div()
                .id(SharedString::from(format!("tex-card-{}", tex_name)))
                .flex()
                .flex_col()
                .items_center()
                .w(px(84.0))
                .py(px(SPACE_2))
                .px(px(SPACE_1))
                .gap(px(SPACE_1))
                .rounded(px(RADIUS_CONTROL))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    let idx = this
                        .selected_block_index
                        .min(this.project.blocks.len().saturating_sub(1));
                    if let Some(blk) = this.project.blocks.get_mut(idx) {
                        *blk.texture.slot_mut(this.active_texture_slot) =
                            TextureReference::still(tex_for_click.clone());
                        this.sync_texture_animation_controls(window, cx);
                        this.mark_project_dirty();
                        this.block_preview_dirty = true;
                        this.thumbnails_dirty = true;
                        cx.notify();
                    }
                }));

            if is_active {
                card = card
                    .bg(studio_selection_bg())
                    .border_1()
                    .border_color(studio_accent());
            } else {
                card = card
                    .bg(studio_raised())
                    .hover(|s| s.bg(studio_raised_hover()));
            }

            if let Some(img_arc) = thumb {
                card = card.child(img(img_arc).w(px(40.0)).h(px(40.0)).rounded(px(2.0)));
            }
            card.child(
                div()
                    .text_xs()
                    .text_color(studio_muted())
                    .truncate()
                    .w_full()
                    .text_center()
                    .child(tex_name),
            )
        }));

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
                    "blocks",
                    "Blocos",
                    app.project.blocks.len(),
                    "Novo bloco",
                    &app.block_filter_input,
                    "Nenhum bloco corresponde.",
                    foldered_entries(
                        app,
                        FolderCollection::Blocks,
                        block_rows,
                        !block_filter.is_empty(),
                    ),
                    !block_filter.is_empty(),
                    |this, _, cx| {
                        this.list_context_menu = None;
                        this.active_popover = Some(ActivePopover::AddBlockMenu {
                            pos: gpui_kit::point(
                                px(this.layout_prefs.nav_width.clamp(160.0, 280.0) - 20.0),
                                px(80.0),
                            ),
                        });
                        cx.notify();
                    },
                    |this, idx, window, cx| {
                        this.selected_block_index = idx;
                        this.active_texture_slot = 0;
                        this.block_preview_dirty = true;
                        this.sync_block_controls(window, cx);
                        cx.notify();
                    },
                    |this, idx, pos, _, cx| {
                        this.selected_block_index = idx;
                        this.active_popover = None;
                        this.list_context_menu = Some(ListContextMenu {
                            kind: ListCollectionKind::Blocks,
                            index: idx,
                            pos,
                        });
                        cx.notify();
                    },
                    folder_actions(FolderCollection::Blocks),
                    cx,
                )),
        )
        .child(render_vertical_resize_handle(
            "blocks-nav-resize",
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
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(studio_text())
                                .child(preview_title),
                        )
                        .child(
                            Button::new("blk-reset-cam")
                                .label("Reset câmera")
                                .h(px(28.0))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.block_camera = OrbitCamera::for_block();
                                    this.block_preview_dirty = true;
                                    cx.notify();
                                })),
                        ),
                ))
                .child(
                    div()
                        .id("block-gl-viewport")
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
                            cx.listener(|this, event: &MouseDownEvent, _, _| {
                                this.drag_mode = DragMode::OrbitBlock;
                                this.last_pointer_pos = Some(event.position);
                            }),
                        )
                        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                            if this.drag_mode == DragMode::OrbitBlock
                                && let Some(prev) = this.last_pointer_pos
                            {
                                let dx = f32::from(event.position.x - prev.x);
                                let dy = f32::from(event.position.y - prev.y);
                                this.block_camera.yaw += dx * 0.01;
                                this.block_camera.pitch =
                                    (this.block_camera.pitch + dy * 0.01).clamp(-1.45, 1.45);
                                this.last_pointer_pos = Some(event.position);
                                this.block_preview_dirty = true;
                                cx.notify();
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, _| {
                                if this.drag_mode == DragMode::OrbitBlock {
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
                                this.block_camera.distance =
                                    (this.block_camera.distance - delta_y * 0.25).clamp(1.2, 8.0);
                                this.block_preview_dirty = true;
                                cx.notify();
                            },
                        ))
                        .when_some(preview_img, |el, img_arc| {
                            el.child(img(img_arc).max_w_full().max_h_full())
                        }),
                )
                .child(render_bottom_dock(
                    "blocks-textures",
                    "Texturas",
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
                "blocks-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("block-props-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .when_some(current_block, |el, block| {
                        el.child(render_block_inspector(app, &block, cx))
                    }),
            );
    }

    root
}

fn render_biome_tint_fields(
    app: &VoxModStudioApp,
    block: &BlockAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement + use<> {
    let kind_index = match block.biome_tint.as_ref().map(|tint| tint.kind) {
        None => 0,
        Some(BiomeTintKind::Grass) => 1,
        Some(BiomeTintKind::Foliage) => 2,
    };
    let face_checkboxes: Vec<Checkbox> = block
        .biome_tint
        .iter()
        .flat_map(|tint| {
            [("top", "Topo"), ("sides", "Lados"), ("bottom", "Base")]
                .map(|(face, label)| (face, label, tint.has_face(face)))
        })
        .map(|(face, label, checked)| {
            Checkbox::new(SharedString::from(format!("blk-tint-face-{face}")))
                .label(label)
                .checked(checked)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    if let Some(tint) = this
                        .project
                        .blocks
                        .get_mut(this.selected_block_index)
                        .and_then(|block| block.biome_tint.as_mut())
                    {
                        tint.set_face(face, *checked);
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }))
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(SPACE_2))
        .child(render_segmented(
            "blk-tint-kind",
            &[
                ("none", "Nenhuma"),
                ("grass", "Grama"),
                ("foliage", "Folhagem"),
            ],
            kind_index,
            |this, index, window, cx| {
                if let Some(block) = this.project.blocks.get_mut(this.selected_block_index) {
                    let kind = match index {
                        1 => Some(BiomeTintKind::Grass),
                        2 => Some(BiomeTintKind::Foliage),
                        _ => None,
                    };
                    block.biome_tint = kind.map(|kind| match block.biome_tint.take() {
                        Some(tint) => BlockBiomeTintSpec { kind, ..tint },
                        None => BlockBiomeTintSpec::new(kind),
                    });
                    this.mark_project_dirty();
                    this.sync_block_controls(window, cx);
                    cx.notify();
                }
            },
            cx,
        ))
        .when(block.biome_tint.is_some(), |element| {
            element
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(SPACE_3))
                        .children(face_checkboxes),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACE_1))
                        .child(
                            div()
                                .text_xs()
                                .text_color(studio_muted())
                                .child("Máscara dos lados"),
                        )
                        .child(render_searchable_select(
                            &app.block_tint_mask_select,
                            "(nenhuma)",
                        )),
                )
        })
}

fn render_block_inspector(
    app: &mut VoxModStudioApp,
    block: &BlockAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let emission_swatch = Hsla::from(Rgba {
        r: block.emission[0].clamp(0.0, 1.0),
        g: block.emission[1].clamp(0.0, 1.0),
        b: block.emission[2].clamp(0.0, 1.0),
        a: 1.0,
    });
    let emission_text = format!(
        "{:.2}, {:.2}, {:.2}",
        block.emission[0], block.emission[1], block.emission[2]
    );
    let light_index = match block.light.as_ref().map(|l| l.kind) {
        None => 0,
        Some(LightKind::Point) | Some(LightKind::Directional) => 1,
        Some(LightKind::Aura) => 2,
        Some(LightKind::Spot) => 3,
    };
    let is_inset = matches!(block.mesh, BlockMeshSpec::BuiltinInsetCube { .. });

    let props_collapsed = app.is_section_collapsed("block-props");
    let physics_collapsed = app.is_section_collapsed("block-physics");
    let light_collapsed = app.is_section_collapsed("block-light");
    let tint_collapsed = app.is_section_collapsed("block-tint");
    let fuel_collapsed = app.is_section_collapsed("block-fuel");
    let rules_collapsed = app.is_section_collapsed("block-rules");
    let tickers_collapsed = app.is_section_collapsed("block-tickers");
    let mono_font = cx.theme().mono_font_family.clone();
    let blast_resistance_value = block.blast_resistance.unwrap_or(1.0);
    let requires_soil = block
        .placement_rules
        .as_ref()
        .and_then(|val| val.get("tag").and_then(serde_json::Value::as_str))
        == Some("soil")
        || block
            .placement_rules
            .as_ref()
            .and_then(|val| val.get("all").and_then(serde_json::Value::as_array))
            .is_some_and(|arr| {
                arr.iter()
                    .any(|item| item.get("tag").and_then(serde_json::Value::as_str) == Some("soil"))
            });
    let requires_sky = block
        .placement_rules
        .as_ref()
        .is_some_and(|val| val.get("has_sky_access").is_some())
        || block
            .placement_rules
            .as_ref()
            .and_then(|val| val.get("all").and_then(serde_json::Value::as_array))
            .is_some_and(|arr| arr.iter().any(|item| item.get("has_sky_access").is_some()));
    let has_support_collapse = block.support_rules.is_some();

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
                        .child(Input::new(&app.block_name_input)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACE_1))
                        .child(div().text_xs().text_color(studio_muted()).child("Malha"))
                        .child(Select::new(&app.mesh_select).placeholder("Selecionar malha…")),
                )
                .when(is_inset, |el| {
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_1))
                            .child(div().text_xs().text_color(studio_muted()).child("Inset"))
                            .child(Input::new(&app.block_inset_input)),
                    )
                })
                .child(
                    Button::new("mesh-import-vox")
                        .label("Importar .vox…")
                        .h(px(28.0))
                        .on_click(cx.listener(|_, _, window, cx| {
                            cx.spawn_in(window, async move |this, cx| {
                                if let Some(handle) = rfd::AsyncFileDialog::new()
                                    .add_filter("MagicaVoxel", &["vox"])
                                    .pick_file()
                                    .await
                                {
                                    let path = handle.path().to_path_buf();
                                    let stem = path
                                        .file_stem()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or("malha");
                                    let _ = this.update_in(cx, |this, window, cx| {
                                        match import_magicavoxel_vox(&path, stem, 3, None) {
                                            Ok(mesh) => {
                                                let mesh_ref = mesh.logical_path.clone();
                                                this.project.vmeshes.insert(mesh_ref.clone(), mesh);
                                                let idx = this.selected_block_index.min(
                                                    this.project.blocks.len().saturating_sub(1),
                                                );
                                                if let Some(blk) = this.project.blocks.get_mut(idx) {
                                                    blk.mesh = BlockMeshSpec::Vmesh(mesh_ref.clone());
                                                }
                                                this.refresh_mesh_select_items(window, cx);
                                                this.mark_project_dirty();
                                                this.block_preview_dirty = true;
                                                this.thumbnails_dirty = true;
                                                this.status_message =
                                                    format!("Malha '{}' importada", mesh_ref);
                                            }
                                            Err(err) => {
                                                this.status_message =
                                                    format!("Erro ao importar .vox: {err}");
                                            }
                                        }
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        })),
                ),
        )
        .child(render_texture_animation_section(app, block, cx))
        .child(render_inspector_section(
            "block-props",
            "Propriedades",
            props_collapsed,
            |this, _, cx| this.toggle_section("block-props", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(
                    Checkbox::new("blk-solid")
                        .label("Sólido")
                        .checked(block.solid)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.solid = *checked;
                                this.mark_project_dirty();
                                this.block_preview_dirty = true;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Checkbox::new("blk-transparent")
                        .label("Transparente")
                        .checked(block.transparent)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.transparent = *checked;
                                this.mark_project_dirty();
                                this.block_preview_dirty = true;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Checkbox::new("blk-cull-neighbors")
                        .label("Oculta faces vizinhas")
                        .checked(block.cull_neighbors)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.cull_neighbors = *checked;
                                this.mark_project_dirty();
                                this.block_preview_dirty = true;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Checkbox::new("blk-inner-faces")
                        .label("Renderiza faces internas")
                        .checked(block.render_inner_faces)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.render_inner_faces = *checked;
                                this.mark_project_dirty();
                                this.block_preview_dirty = true;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Checkbox::new("blk-cull-same")
                        .label("Une blocos iguais")
                        .checked(block.cull_same_block)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.cull_same_block = *checked;
                                this.mark_project_dirty();
                                this.block_preview_dirty = true;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Checkbox::new("blk-shadows")
                        .label("Projeta sombras")
                        .checked(block.cast_shadows)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.cast_shadows = *checked;
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACE_1))
                        .child(
                            div()
                                .text_xs()
                                .text_color(studio_muted())
                                .child("Tags (separadas por vírgula)"),
                        )
                        .child(Input::new(&app.block_tags_input)),
                ),
            cx,
        ))
        .child(render_inspector_section(
            "block-tint",
            "Cor do Bioma",
            tint_collapsed,
            |this, _, cx| this.toggle_section("block-tint", cx),
            render_biome_tint_fields(app, block, cx),
            cx,
        ))
        .child(render_inspector_section(
            "block-physics",
            "Física",
            physics_collapsed,
            |this, _, cx| this.toggle_section("block-physics", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(
                    Checkbox::new("blk-phys-blocking")
                        .label("Bloqueia colisão")
                        .checked(block.physics.blocking)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.physics.blocking = *checked;
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Checkbox::new("blk-phys-hittable")
                        .label("Alvejável por raycast")
                        .checked(block.physics.hittable)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.physics.hittable = *checked;
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                ),
            cx,
        ))
        .child(render_inspector_section(
            "block-light",
            "Luz",
            light_collapsed,
            |this, _, cx| this.toggle_section("block-light", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(render_color_field(
                    "Emissão",
                    emission_swatch,
                    &emission_text,
                    ColorPicker::new(&app.emission_color_picker),
                ))
                .child(render_segmented(
                    "blk-light-kind",
                    &[
                        ("none", "Sem luz"),
                        ("point", "Point"),
                        ("aura", "Aura"),
                        ("spot", "Spot"),
                    ],
                    light_index,
                    |this, idx, _, cx| {
                        let block_idx = this
                            .selected_block_index
                            .min(this.project.blocks.len().saturating_sub(1));
                        if let Some(blk) = this.project.blocks.get_mut(block_idx) {
                            let cur = blk.light.clone().unwrap_or_default();
                            blk.light = match idx {
                                1 => Some(BlockLightSpec {
                                    kind: LightKind::Point,
                                    intensity: cur.intensity.max(1.0),
                                    range: cur.range.max(8.0),
                                    ..cur
                                }),
                                2 => Some(BlockLightSpec {
                                    kind: LightKind::Aura,
                                    intensity: cur.intensity.max(1.0),
                                    range: cur.range.max(6.0),
                                    ..cur
                                }),
                                3 => Some(BlockLightSpec {
                                    kind: LightKind::Spot,
                                    intensity: cur.intensity.max(1.5),
                                    range: cur.range.max(12.0),
                                    outer_angle: cur.outer_angle.max(35.0),
                                    ..cur
                                }),
                                _ => None,
                            };
                            this.mark_project_dirty();
                            cx.notify();
                        }
                    },
                    cx,
                ))
                .when_some(block.light.as_ref(), |el, light| {
                    el.child(
                        Checkbox::new("blk-light-dynamic")
                            .label("Luz dinâmica (ECS)")
                            .checked(light.dynamic)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                let idx = this
                                    .selected_block_index
                                    .min(this.project.blocks.len().saturating_sub(1));
                                if let Some(blk) = this.project.blocks.get_mut(idx)
                                    && let Some(light) = blk.light.as_mut()
                                {
                                    light.dynamic = *checked;
                                    this.mark_project_dirty();
                                    cx.notify();
                                }
                            })),
                    )
                }),
            cx,
        ))
        .child(render_inspector_section(
            "block-fuel",
            "Combustível",
            fuel_collapsed,
            |this, _, cx| this.toggle_section("block-fuel", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .child(
                    Checkbox::new("blk-fuel-enabled")
                        .label("Consome combustível")
                        .checked(block.fuel.is_some())
                        .on_click(cx.listener(|this, checked: &bool, window, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            let default_next = this
                                .project
                                .blocks
                                .first()
                                .map(|b| b.name.clone())
                                .unwrap_or_else(|| "air".to_string());
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.fuel = if *checked {
                                    Some(BlockFuelSpec {
                                        capacity: 3600.0,
                                        tick_period: 30,
                                        min_light_scale: 0.2,
                                        depleted_block: default_next,
                                        ..BlockFuelSpec::default()
                                    })
                                } else {
                                    None
                                };
                                this.mark_project_dirty();
                                this.sync_block_controls(window, cx);
                                cx.notify();
                            }
                        })),
                )
                .when_some(block.fuel.as_ref(), |el, fuel| {
                    let mono = cx.theme().mono_font_family.clone();
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(studio_muted())
                                    .child("Capacidade / Período"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(mono)
                                    .text_color(studio_text())
                                    .child(format!("{} / {} ticks", fuel.capacity, fuel.tick_period)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_1))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(studio_muted())
                                    .child("Próximo bloco"),
                            )
                            .child(render_searchable_select(
                                &app.fuel_depleted_select,
                                "Selecionar bloco…",
                            )),
                    )
                }),
            cx,
        ))
        .child(render_inspector_section(
            "block-rules",
            "Regras e Comportamento",
            rules_collapsed,
            |this, _, cx| this.toggle_section("block-rules", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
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
                                .child("Resistência à explosão"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono_font.clone())
                                .text_color(studio_text())
                                .child(format!("{blast_resistance_value:.1}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(SPACE_1))
                        .child(blast_preset_button("br-fragil", "Frágil", Some(0.5), cx))
                        .child(blast_preset_button("br-padrao", "Padrão", None, cx))
                        .child(blast_preset_button("br-pedra", "Pedra", Some(6.0), cx))
                        .child(blast_preset_button("br-obsidiana", "Obsidiana", Some(100.0), cx))
                        .child(blast_preset_button("br-indestr", "Máxima", Some(3_600_000.0), cx)),
                )
                .child(
                    Checkbox::new("blk-rule-soil")
                        .label("Exigir solo abaixo (colocação)")
                        .checked(requires_soil)
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.placement_rules = compose_placement_rules(*checked, requires_sky);
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Checkbox::new("blk-rule-sky")
                        .label("Exigir acesso ao céu")
                        .checked(requires_sky)
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.placement_rules = compose_placement_rules(requires_soil, *checked);
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Checkbox::new("blk-rule-support")
                        .label("Colapsar ao perder suporte")
                        .checked(has_support_collapse)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.support_rules = if *checked {
                                    Some(serde_json::json!({
                                        "condition": { "block_at_offset": [0, -1, 0], "tag": "soil" },
                                        "on_lost": "break"
                                    }))
                                } else {
                                    None
                                };
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Checkbox::new("blk-rule-explosive")
                        .label("Bloco explosivo")
                        .checked(block.explosive.is_some())
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            let idx = this
                                .selected_block_index
                                .min(this.project.blocks.len().saturating_sub(1));
                            if let Some(blk) = this.project.blocks.get_mut(idx) {
                                blk.explosive = if *checked {
                                    Some(BlockExplosiveSpec::default())
                                } else {
                                    None
                                };
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .when_some(block.explosive.as_ref(), |el, explosive| {
                    el.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_1))
                            .p(px(SPACE_2))
                            .rounded(px(RADIUS_CONTROL))
                            .bg(studio_field())
                            .border_1()
                            .border_color(studio_border())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .child(div().text_xs().text_color(studio_muted()).child("Potência / Raio"))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_family(mono_font.clone())
                                            .text_color(studio_text())
                                            .child(format!("{:.1} / {:.1} vox", explosive.power, explosive.radius)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .child(div().text_xs().text_color(studio_muted()).child("Pavio / Cadeia"))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_family(mono_font.clone())
                                            .text_color(studio_text())
                                            .child(format!("{} / {} ticks", explosive.fuse_ticks, explosive.chain_delay_ticks)),
                                    ),
                            )
                            .child(
                                Checkbox::new("blk-exp-on-broken")
                                    .label("Detonar ao quebrar")
                                    .checked(explosive.trigger_on_broken)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        let idx = this
                                            .selected_block_index
                                            .min(this.project.blocks.len().saturating_sub(1));
                                        if let Some(blk) = this.project.blocks.get_mut(idx)
                                            && let Some(exp) = blk.explosive.as_mut()
                                        {
                                            exp.trigger_on_broken = *checked;
                                            this.mark_project_dirty();
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                }),
            cx,
        ))
        .child(render_inspector_section(
            "block-tickers",
            "Tickers Aleatórios",
            tickers_collapsed,
            |this, _, cx| this.toggle_section("block-tickers", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .children(block.random_tickers.iter().enumerate().map(|(ticker_idx, entry)| {
                    let preview = format_mtth_preview(entry.mean_interval_seconds);
                    let extra_summary = format_ticker_extra_summary(&entry.extra);
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(SPACE_2))
                        .p(px(SPACE_2))
                        .rounded(px(RADIUS_CONTROL))
                        .bg(studio_field())
                        .border_1()
                        .border_color(studio_border())
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(SPACE_1))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono_font.clone())
                                        .text_color(studio_text())
                                        .child(entry.ticker.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(mono_font.clone())
                                        .text_color(studio_muted())
                                        .child(preview),
                                )
                                .when(!extra_summary.is_empty(), |element| {
                                    element.child(
                                        div()
                                            .text_xs()
                                            .font_family(mono_font.clone())
                                            .text_color(studio_muted())
                                            .child(extra_summary),
                                    )
                                }),
                        )
                        .child(
                            Button::new(("blk-ticker-rm", ticker_idx))
                                .label("Remover")
                                .text_color(studio_danger())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let idx = this
                                        .selected_block_index
                                        .min(this.project.blocks.len().saturating_sub(1));
                                    if let Some(blk) = this.project.blocks.get_mut(idx)
                                        && ticker_idx < blk.random_tickers.len()
                                    {
                                        blk.random_tickers.remove(ticker_idx);
                                        this.mark_project_dirty();
                                        cx.notify();
                                    }
                                })),
                        )
                }))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(SPACE_1))
                        .child(add_ticker_preset_button("tk-stage", "+ Estágio", "vox:stage_transform", 300.0, cx))
                        .child(add_ticker_preset_button("tk-col", "+ Colunar", "vox:column_growth", 120.0, cx))
                        .child(add_ticker_preset_button("tk-spr", "+ Espalhar", "vox:block_spread", 180.0, cx))
                        .child(add_ticker_preset_button("tk-leaf", "+ Folhas", "vox:leaf_decay", 60.0, cx))
                        .child(add_ticker_preset_button("tk-sap", "+ Muda", "vox:sapling_growth", 180.0, cx)),
                ),
            cx,
        ))
        .child(render_block_audio_section(app, cx))
        .child(render_component_attachments_section(
            app,
            AttachmentTarget::Block(
                app.selected_block_index
                    .min(app.project.blocks.len().saturating_sub(1)),
            ),
            cx,
        ))
        .child(render_event_bindings_section(
            app,
            EventBindingTarget::Block(
                app.selected_block_index
                    .min(app.project.blocks.len().saturating_sub(1)),
            ),
            cx,
        ))
}

fn active_slot_texture(spec: &BlockTextureSpec, slot: usize) -> &TextureReference {
    let slots = spec.slots();
    slots[slot % slots.len()]
}

fn compose_placement_rules(require_soil: bool, require_sky: bool) -> Option<serde_json::Value> {
    match (require_soil, require_sky) {
        (false, false) => None,
        (true, false) => Some(serde_json::json!({ "block_at_offset": [0, -1, 0], "tag": "soil" })),
        (false, true) => Some(serde_json::json!({ "has_sky_access": 32 })),
        (true, true) => Some(serde_json::json!({
            "all": [
                { "block_at_offset": [0, -1, 0], "tag": "soil" },
                { "has_sky_access": 32 }
            ]
        })),
    }
}

fn blast_preset_button(
    id: &'static str,
    label: &'static str,
    value: Option<f32>,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    Button::new(id)
        .label(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            let idx = this
                .selected_block_index
                .min(this.project.blocks.len().saturating_sub(1));
            if let Some(blk) = this.project.blocks.get_mut(idx) {
                blk.blast_resistance = value;
                this.mark_project_dirty();
                cx.notify();
            }
        }))
}

fn format_ticker_extra_summary(extra: &serde_json::Map<String, serde_json::Value>) -> String {
    extra
        .iter()
        .map(|(key, value)| {
            let formatted = match value {
                serde_json::Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            format!("{key}={formatted}")
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn add_ticker_preset_button(
    id: &'static str,
    label: &'static str,
    ticker_id: &'static str,
    mean_interval_seconds: f32,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    Button::new(id)
        .label(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            let idx = this
                .selected_block_index
                .min(this.project.blocks.len().saturating_sub(1));
            if let Some(blk) = this.project.blocks.get_mut(idx) {
                blk.random_tickers.push(BlockRandomTickerSpec {
                    ticker: ticker_id.to_string(),
                    mean_interval_seconds,
                    extra: serde_json::Map::new(),
                });
                this.mark_project_dirty();
                cx.notify();
            }
        }))
}
