use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::color_picker::ColorPicker;
use gpui_kit::component::input::Input;
use gpui_kit::component::label::Label;
use gpui_kit::component::select::Select;
use gpui_kit::*;

use crate::gl_renderer::OrbitCamera;
use crate::io::{import_magicavoxel_vox, import_texture_png};
use crate::model::{
    BlockAsset, BlockFuelSpec, BlockLightSpec, BlockMeshSpec, BlockTextureSpec, LightKind,
};
use crate::ui::app_shell::{DragMode, VoxModStudioApp};

pub fn render_blocks_tab(
    app: &mut VoxModStudioApp,
    _window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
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

    let filtered_blocks: Vec<(usize, String, Option<std::sync::Arc<RenderImage>>)> = app
        .project
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| block_filter.is_empty() || b.name.to_lowercase().contains(&block_filter))
        .map(|(i, b)| (i, b.name.clone(), app.block_icons.get(&b.name).cloned()))
        .collect();

    let filtered_textures: Vec<(String, Option<std::sync::Arc<RenderImage>>)> = app
        .project
        .textures
        .keys()
        .filter(|name| texture_filter.is_empty() || name.to_lowercase().contains(&texture_filter))
        .map(|name| (name.clone(), app.texture_thumbnails.get(name).cloned()))
        .collect();

    let current_block = app.project.blocks.get(selected_idx).cloned();
    let preview_img = app.block_viewport_cache.image();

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
                .child(Label::new("Blocos do Mod").text_sm())
                .child(Input::new(&app.block_filter_input))
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(Button::new("blk-add").primary().label("+ Novo").on_click(
                            cx.listener(|this, _, window, cx| {
                                let default_tex = this
                                    .project
                                    .textures
                                    .keys()
                                    .next()
                                    .cloned()
                                    .unwrap_or_else(|| "stone".to_string());
                                let name = format!("bloco_{}", this.project.blocks.len() + 1);
                                this.project
                                    .blocks
                                    .push(BlockAsset::default_new(name, default_tex));
                                this.selected_block_index = this.project.blocks.len() - 1;
                                this.active_texture_slot = 0;
                                this.mark_project_dirty();
                                this.block_preview_dirty = true;
                                this.thumbnails_dirty = true;
                                this.sync_block_controls(window, cx);
                                cx.notify();
                            }),
                        ))
                        .child(
                            Button::new("blk-dup")
                                .label("Duplicar")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(src) =
                                        this.project.blocks.get(this.selected_block_index).cloned()
                                    {
                                        let mut copy = src;
                                        copy.name = format!("{}_copia", copy.name);
                                        this.project.blocks.push(copy);
                                        this.selected_block_index = this.project.blocks.len() - 1;
                                        this.mark_project_dirty();
                                        this.block_preview_dirty = true;
                                        this.thumbnails_dirty = true;
                                        this.sync_block_controls(window, cx);
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(Button::new("blk-del").label("X").on_click(cx.listener(
                            |this, _, window, cx| {
                                if this.project.blocks.len() > 1
                                    && this.selected_block_index < this.project.blocks.len()
                                {
                                    this.project.blocks.remove(this.selected_block_index);
                                    this.selected_block_index = this
                                        .selected_block_index
                                        .min(this.project.blocks.len().saturating_sub(1));
                                    this.mark_project_dirty();
                                    this.block_preview_dirty = true;
                                    this.thumbnails_dirty = true;
                                    this.sync_block_controls(window, cx);
                                    cx.notify();
                                }
                            },
                        ))),
                )
                .child(
                    div()
                        .id("blocks-list-scroll")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap_1()
                        .overflow_y_scroll()
                        .children(filtered_blocks.into_iter().map(|(idx, name, icon_opt)| {
                            let is_sel = idx == selected_idx;
                            let btn = Button::new(("blk-item", idx)).label(name);
                            let btn = if is_sel { btn.primary() } else { btn };
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded_sm()
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(theme.border)
                                        .bg(theme.background)
                                        .children(icon_opt.map(|ic| img(ic).size_full())),
                                )
                                .child(div().flex_1().child(btn.on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.selected_block_index = idx;
                                        this.active_texture_slot = 0;
                                        this.block_preview_dirty = true;
                                        this.sync_block_controls(window, cx);
                                        cx.notify();
                                    },
                                ))))
                        })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_3()
                .overflow_hidden()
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
                                    Label::new(
                                        "Preview 3D OpenGL (arraste para girar, scroll = zoom)",
                                    )
                                    .text_sm(),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .child(
                                            Button::new("blk-save-edits")
                                                .primary()
                                                .label("Salvar Edicoes")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.save_blocks_edits();
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            Button::new("blk-discard-edits")
                                                .label("Descartar Edicoes")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.discard_blocks_edits(window, cx);
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            Button::new("blk-cam-reset")
                                                .label("Reset Camera")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.block_camera = OrbitCamera::for_block();
                                                    this.block_preview_dirty = true;
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("block-gl-viewport")
                                .w(px(480.0))
                                .h(px(360.0))
                                .rounded_sm()
                                .overflow_hidden()
                                .border_1()
                                .border_color(theme.border)
                                .bg(rgb(0x1b1e26))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, event: &MouseDownEvent, _, _| {
                                        this.drag_mode = DragMode::OrbitBlock;
                                        this.last_pointer_pos = Some(event.position);
                                    }),
                                )
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(|this, event: &MouseDownEvent, _, _| {
                                        this.drag_mode = DragMode::OrbitBlock;
                                        this.last_pointer_pos = Some(event.position);
                                    }),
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
                                        if this.drag_mode == DragMode::OrbitBlock {
                                            if let Some(prev) = this.last_pointer_pos {
                                                let dx: f32 = (event.position.x - prev.x).into();
                                                let dy: f32 = (event.position.y - prev.y).into();
                                                this.block_camera.orbit(dx, dy);
                                                this.block_preview_dirty = true;
                                                cx.notify();
                                            }
                                            this.last_pointer_pos = Some(event.position);
                                        }
                                    },
                                ))
                                .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                                    let delta_y: f32 = match event.delta {
                                        ScrollDelta::Lines(p) => p.y,
                                        ScrollDelta::Pixels(p) => f32::from(p.y) / 40.0,
                                    };
                                    this.block_camera.zoom(delta_y);
                                    this.block_preview_dirty = true;
                                    cx.notify();
                                }))
                                .children(preview_img.map(|image| img(image).size_full())),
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
                        .overflow_hidden()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .child(Label::new("Textura do Bloco por Face").text_sm())
                                .child(
                                    div()
                                        .w(px(220.0))
                                        .child(Input::new(&app.texture_filter_input)),
                                )
                                .child(
                                    Button::new("blk-import-png")
                                        .primary()
                                        .label("Importar PNG...")
                                        .on_click(cx.listener(|_, _, window, cx| {
                                            cx.spawn_in(window, async move |this, cx| {
                                                if let Some(handle) = rfd::AsyncFileDialog::new()
                                                    .add_filter("PNG", &["png"])
                                                    .pick_file()
                                                    .await
                                                {
                                                    let path = handle.path().to_path_buf();
                                                    let imported = import_texture_png(&path, None);
                                                    let _ = this.update_in(cx, |this, _, cx| {
                                                        match imported {
                                                            Ok(tex) => {
                                                                let name = tex.logical_name.clone();
                                                                this.project
                                                                    .textures
                                                                    .insert(name.clone(), tex);
                                                                if let Some(blk) =
                                                                    this.project.blocks.get_mut(
                                                                        this.selected_block_index,
                                                                    )
                                                                {
                                                                    blk.texture.set_slot(
                                                                        this.active_texture_slot,
                                                                        name.clone(),
                                                                    );
                                                                }
                                                                this.status_message = format!(
                                                                    "Textura '{}' importada",
                                                                    name
                                                                );
                                                                this.mark_project_dirty();
                                                                this.block_preview_dirty = true;
                                                                this.thumbnails_dirty = true;
                                                            }
                                                            Err(err) => {
                                                                this.status_message = format!(
                                                                    "Erro ao importar PNG: {err}"
                                                                );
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
                        .child(render_texture_selector(
                            app,
                            current_block.as_ref(),
                            &filtered_textures,
                            cx,
                        )),
                ),
        )
        .child(
            div()
                .id("block-props-scroll")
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
                .child(render_block_properties(app, current_block.as_ref(), cx)),
        )
}

fn render_texture_selector(
    app: &VoxModStudioApp,
    block: Option<&BlockAsset>,
    filtered_textures: &[(String, Option<std::sync::Arc<RenderImage>>)],
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let Some(block) = block else {
        return div().child(Label::new("Selecione um bloco"));
    };

    let active_slot = app.active_texture_slot;
    let slots = block.texture.slot_names();
    let active_tex_name = slots
        .get(active_slot)
        .map(|(_, tex)| *tex)
        .unwrap_or("")
        .to_string();

    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap_2()
        .overflow_hidden()
        .child(
            div().flex().items_center().justify_between().child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        Button::new("tex-mode-all")
                            .label("Todas (All)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(blk) =
                                    this.project.blocks.get_mut(this.selected_block_index)
                                {
                                    let p = blk.texture.primary_name().to_string();
                                    blk.texture = BlockTextureSpec::All(p);
                                    this.active_texture_slot = 0;
                                    this.mark_project_dirty();
                                    this.block_preview_dirty = true;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("tex-mode-tsb")
                            .label("Topo / Lados / Base")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(blk) =
                                    this.project.blocks.get_mut(this.selected_block_index)
                                {
                                    let faces = blk.texture.face_textures();
                                    blk.texture = BlockTextureSpec::TopSidesBottom {
                                        top: faces[2].to_string(),
                                        sides: faces[0].to_string(),
                                        bottom: faces[3].to_string(),
                                    };
                                    this.active_texture_slot = 0;
                                    this.mark_project_dirty();
                                    this.block_preview_dirty = true;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("tex-mode-6")
                            .label("6 Faces")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(blk) =
                                    this.project.blocks.get_mut(this.selected_block_index)
                                {
                                    let faces = blk.texture.face_textures();
                                    blk.texture = BlockTextureSpec::SixFaces {
                                        top: faces[2].to_string(),
                                        bottom: faces[3].to_string(),
                                        front: faces[4].to_string(),
                                        back: faces[5].to_string(),
                                        left: faces[1].to_string(),
                                        right: faces[0].to_string(),
                                    };
                                    this.active_texture_slot = 0;
                                    this.mark_project_dirty();
                                    this.block_preview_dirty = true;
                                    cx.notify();
                                }
                            })),
                    ),
            ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(
                    slots
                        .into_iter()
                        .enumerate()
                        .map(|(sidx, (label, tex_name))| {
                            let is_sel = sidx == active_slot;
                            let thumb = app.texture_thumbnails.get(tex_name).cloned();
                            let btn = Button::new(("face-slot", sidx))
                                .label(format!("{}: {}", label, tex_name));
                            let btn = if is_sel { btn.primary() } else { btn };
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .w(px(20.0))
                                        .h(px(20.0))
                                        .rounded_sm()
                                        .overflow_hidden()
                                        .border_1()
                                        .border_color(theme.border)
                                        .children(thumb.map(|im| img(im).size_full())),
                                )
                                .child(btn.on_click(cx.listener(move |this, _, _, cx| {
                                    this.active_texture_slot = sidx;
                                    cx.notify();
                                })))
                        }),
                ),
        )
        .child(
            div()
                .id("textures-gallery-scroll")
                .flex()
                .flex_wrap()
                .flex_1()
                .gap_2()
                .overflow_y_scroll()
                .children(filtered_textures.iter().enumerate().map(
                    |(i, (tex_name, thumb_opt))| {
                        let is_active = tex_name == &active_tex_name;
                        let tname = tex_name.clone();
                        let border_col = if is_active {
                            theme.primary
                        } else {
                            theme.border
                        };
                        div()
                            .id(("tex-card", i))
                            .flex()
                            .flex_col()
                            .items_center()
                            .w(px(86.0))
                            .p_1()
                            .gap_1()
                            .rounded_sm()
                            .border_1()
                            .border_color(border_col)
                            .bg(theme.background)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(blk) =
                                    this.project.blocks.get_mut(this.selected_block_index)
                                {
                                    blk.texture
                                        .set_slot(this.active_texture_slot, tname.clone());
                                    this.mark_project_dirty();
                                    this.block_preview_dirty = true;
                                    this.thumbnails_dirty = true;
                                    cx.notify();
                                }
                            }))
                            .child(
                                div()
                                    .w(px(40.0))
                                    .h(px(40.0))
                                    .rounded_sm()
                                    .overflow_hidden()
                                    .children(thumb_opt.clone().map(|im| img(im).size_full())),
                            )
                            .child(Label::new(tex_name.clone()).text_xs())
                    },
                )),
        )
}

fn render_block_properties(
    app: &VoxModStudioApp,
    block: Option<&BlockAsset>,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let Some(block) = block else {
        return div().child(Label::new("Nenhum bloco selecionado"));
    };

    let vmesh_stats = match &block.mesh {
        BlockMeshSpec::Vmesh(path) => app.project.vmeshes.get(path).map(|m| {
            format!(
                "LODs: {} | meshlets: {} | verts: {} | tris: {}",
                m.lod_count, m.meshlet_count, m.vertex_count, m.triangle_count
            )
        }),
        _ => None,
    };
    let is_inset = matches!(block.mesh, BlockMeshSpec::BuiltinInsetCube { .. });

    let light_desc = block
        .light
        .as_ref()
        .map(|l| {
            format!(
                "{} | int={:.1} range={:.1}",
                l.kind.as_str(),
                l.intensity,
                l.range
            )
        })
        .unwrap_or_else(|| "Nenhuma".to_string());

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(Label::new("Nome do Bloco").text_xs())
        .child(Input::new(&app.block_name_input))
        .child(Label::new("Malha do Bloco").text_sm())
        .child(Select::new(&app.mesh_select))
        .children(is_inset.then(|| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Label::new("Inset (0..0.49):").text_xs())
                .child(div().w(px(100.0)).child(Input::new(&app.block_inset_input)))
        }))
        .children(vmesh_stats.map(|s| Label::new(s).text_xs()))
        .child(
            Button::new("mesh-import-vox")
                .primary()
                .label("Importar .vox (MagicaVoxel)...")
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
                                .unwrap_or("custom_mesh")
                                .to_string();
                            let imported = import_magicavoxel_vox(&path, &stem, 3, None);
                            let _ = this.update_in(cx, |this, window, cx| {
                                match imported {
                                    Ok(mesh) => {
                                        let logical = mesh.logical_path.clone();
                                        let tris = mesh.triangle_count;
                                        this.project.vmeshes.insert(logical.clone(), mesh);
                                        if let Some(blk) =
                                            this.project.blocks.get_mut(this.selected_block_index)
                                        {
                                            blk.mesh = BlockMeshSpec::Vmesh(logical.clone());
                                            blk.solid = false;
                                        }
                                        this.status_message = format!(
                                            "Malha '{}' importada ({} tris)",
                                            logical, tris
                                        );
                                        this.mark_project_dirty();
                                        this.block_preview_dirty = true;
                                        this.thumbnails_dirty = true;
                                        this.refresh_mesh_select_items(window, cx);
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
        )
        .child(Label::new("Propriedades").text_sm())
        .child(
            Checkbox::new("blk-solid")
                .label("Solido (solid)")
                .checked(block.solid)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                        blk.solid = *checked;
                        this.mark_project_dirty();
                        this.block_preview_dirty = true;
                        cx.notify();
                    }
                })),
        )
        .child(
            Checkbox::new("blk-transparent")
                .label("Transparente (transparent)")
                .checked(block.transparent)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                        blk.transparent = *checked;
                        this.mark_project_dirty();
                        this.block_preview_dirty = true;
                        cx.notify();
                    }
                })),
        )
        .child(
            Checkbox::new("blk-shadows")
                .label("Projeta Sombras (cast_shadows)")
                .checked(block.cast_shadows)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                        blk.cast_shadows = *checked;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                })),
        )
        .child(Label::new("Fisica").text_sm())
        .child(
            Checkbox::new("blk-blocking")
                .label("Bloqueia Colisao (physics.blocking)")
                .checked(block.physics.blocking)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                        blk.physics.blocking = *checked;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                })),
        )
        .child(
            Checkbox::new("blk-hittable")
                .label("Alvejavel por Raycast (physics.hittable)")
                .checked(block.physics.hittable)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                        blk.physics.hittable = *checked;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                })),
        )
        .child(Label::new("Emissao RGB").text_sm())
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ColorPicker::new(&app.emission_color_picker))
                .child(Label::new(format!(
                    "[{:.2}, {:.2}, {:.2}]",
                    block.emission[0], block.emission[1], block.emission[2]
                )))
                .child(
                    Button::new("emiss-clear")
                        .label("Zerar")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(blk) =
                                this.project.blocks.get_mut(this.selected_block_index)
                            {
                                blk.emission = [0.0, 0.0, 0.0];
                                this.emission_color_picker.update(cx, |p, cx| {
                                    p.set_value(
                                        Hsla::from(Rgba {
                                            r: 0.0,
                                            g: 0.0,
                                            b: 0.0,
                                            a: 1.0,
                                        }),
                                        window,
                                        cx,
                                    );
                                });
                                this.mark_project_dirty();
                                this.block_preview_dirty = true;
                                cx.notify();
                            }
                        })),
                ),
        )
        .child(Label::new(format!("Luz Dinamica: {}", light_desc)).text_sm())
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .child(
                    Button::new("light-none")
                        .label("Sem Luz")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(blk) =
                                this.project.blocks.get_mut(this.selected_block_index)
                            {
                                blk.light = None;
                                blk.light_reference = None;
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Button::new("light-point")
                        .label("Point")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(blk) =
                                this.project.blocks.get_mut(this.selected_block_index)
                            {
                                blk.light_reference = None;
                                blk.light = Some(BlockLightSpec {
                                    kind: LightKind::Point,
                                    ..BlockLightSpec::default()
                                });
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Button::new("light-aura")
                        .label("Aura")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(blk) =
                                this.project.blocks.get_mut(this.selected_block_index)
                            {
                                blk.light_reference = None;
                                blk.light = Some(BlockLightSpec {
                                    kind: LightKind::Aura,
                                    ..BlockLightSpec::default()
                                });
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    Button::new("light-spot")
                        .label("Spot")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(blk) =
                                this.project.blocks.get_mut(this.selected_block_index)
                            {
                                blk.light_reference = None;
                                blk.light = Some(BlockLightSpec {
                                    kind: LightKind::Spot,
                                    ..BlockLightSpec::default()
                                });
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                ),
        )
        .child(Label::new("Combustivel (Stateful)").text_sm())
        .child(
            Checkbox::new("blk-fuel-enabled")
                .label("Habilitar consumo de combustivel")
                .checked(block.fuel.is_some())
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    if let Some(blk) = this.project.blocks.get_mut(this.selected_block_index) {
                        blk.fuel = if *checked {
                            Some(BlockFuelSpec::default())
                        } else {
                            None
                        };
                        this.mark_project_dirty();
                        cx.notify();
                    }
                })),
        )
        .children(block.fuel.clone().map(|fuel| {
            let mod_id = app.project.manifest.id.clone();
            let block_names: Vec<String> = app
                .project
                .blocks
                .iter()
                .map(|item| format!("{}:{}", mod_id, item.name))
                .collect();
            let current_depleted = if fuel.depleted_block.is_empty() {
                "Manter".to_string()
            } else {
                fuel.depleted_block.clone()
            };
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Label::new(format!(
                                "Capacidade: {:.0} | Taxa/tick: {:.2} | Periodo: {} ticks",
                                fuel.capacity, fuel.burn_rate_per_tick, fuel.tick_period
                            ))
                            .text_xs(),
                        )
                        .child(
                            Button::new("fuel-cap-minus")
                                .label("-600")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(blk) =
                                        this.project.blocks.get_mut(this.selected_block_index)
                                        && let Some(spec) = &mut blk.fuel
                                    {
                                        spec.capacity = (spec.capacity - 600.0).max(60.0);
                                        this.mark_project_dirty();
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            Button::new("fuel-cap-plus")
                                .label("+600")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(blk) =
                                        this.project.blocks.get_mut(this.selected_block_index)
                                        && let Some(spec) = &mut blk.fuel
                                    {
                                        spec.capacity += 600.0;
                                        this.mark_project_dirty();
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .child(
                    Checkbox::new("blk-fuel-modulate-light")
                        .label(format!(
                            "Modular luz (limiar {:.2}, min {:.2})",
                            fuel.low_fuel_threshold, fuel.min_light_scale
                        ))
                        .checked(fuel.modulate_light)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            if let Some(blk) =
                                this.project.blocks.get_mut(this.selected_block_index)
                                && let Some(spec) = &mut blk.fuel
                            {
                                spec.modulate_light = *checked;
                                this.mark_project_dirty();
                                cx.notify();
                            }
                        })),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Label::new(format!("Bloco ao esgotar: {}", current_depleted)).text_xs(),
                        )
                        .child(
                            Button::new("fuel-depleted-cycle")
                                .label("Proximo bloco")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(blk) =
                                        this.project.blocks.get_mut(this.selected_block_index)
                                        && let Some(spec) = &mut blk.fuel
                                    {
                                        let mut options =
                                            vec![String::new(), "air".to_string()];
                                        options.extend(block_names.iter().cloned());
                                        let next_index = options
                                            .iter()
                                            .position(|item| item == &spec.depleted_block)
                                            .map(|index| (index + 1) % options.len())
                                            .unwrap_or(0);
                                        spec.depleted_block = options[next_index].clone();
                                        this.mark_project_dirty();
                                        cx.notify();
                                    }
                                })),
                        ),
                )
        }))
}
