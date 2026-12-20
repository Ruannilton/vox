use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Editor, Input};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::model::{ScriptLanguage, WorldgenConfig, extract_slang_implementations};
use crate::ui::app_shell::{
    ListCollectionKind, ListContextMenu, ScriptEditorMode, VoxModStudioApp,
};
use crate::ui::controls::{
    ListPanelRow, render_bottom_dock, render_inspector_section, render_list_panel,
    render_segmented, render_vertical_resize_handle, render_workspace_toolbar,
};
use crate::ui::theme::{
    RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, studio_border, studio_field, studio_info,
    studio_muted, studio_ok, studio_raised, studio_surface, studio_text,
};
use crate::wasm_compiler::inspect_wasm_exports;

pub fn render_scripts_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let mono = cx.theme().mono_font_family.clone();
    let is_slang = app.script_editor_mode == ScriptEditorMode::WorldgenSlang;
    let is_ecs = app.script_editor_mode == ScriptEditorMode::EcsWasm;
    let filter_text = app.script_filter_input.read(cx).value().to_lowercase();

    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let dock_collapsed = app.layout_prefs.dock_collapsed;

    let rows: Vec<ListPanelRow> = if is_slang {
        app.project
            .worldgen_scripts
            .iter()
            .enumerate()
            .filter(|(_, s)| filter_text.is_empty() || s.name.to_lowercase().contains(&filter_text))
            .map(|(idx, s)| ListPanelRow {
                index: idx,
                label: s.name.clone(),
                badge: Some("SLANG".to_string()),
                thumbnail: None,
                swatch: None,
                selected: idx == app.selected_worldgen_script_index,
            })
            .collect()
    } else {
        let scripts = if is_ecs {
            &app.project.ecs_scripts
        } else {
            &app.project.scripts
        };
        scripts
            .iter()
            .enumerate()
            .filter(|(_, s)| filter_text.is_empty() || s.name.to_lowercase().contains(&filter_text))
            .map(|(idx, s)| {
                let lang_tag = match s.language {
                    ScriptLanguage::C => "C",
                    ScriptLanguage::Rust => "RS",
                };
                ListPanelRow {
                    index: idx,
                    label: s.name.clone(),
                    badge: Some(lang_tag.to_string()),
                    thumbnail: None,
                    swatch: None,
                    selected: idx == app.selected_script_index,
                }
            })
            .collect()
    };

    let list_title = if is_slang {
        "Shaders Worldgen"
    } else if is_ecs {
        "Scripts ECS Wasm"
    } else {
        "Scripts Wasm"
    };
    let list_count = if is_slang {
        app.project.worldgen_scripts.len()
    } else if is_ecs {
        app.project.ecs_scripts.len()
    } else {
        app.project.scripts.len()
    };

    let nav_panel = div()
        .flex()
        .flex_col()
        .w(px(nav_width))
        .h_full()
        .flex_none()
        .bg(studio_surface())
        .child(
            div()
                .p(px(SPACE_2))
                .pb(px(0.0))
                .child(render_segmented(
                    "scripts-mode",
                    &[("wasm", "Wasm"), ("ecs", "ECS Wasm"), ("slang", "Slang WG")],
                    match app.script_editor_mode {
                        ScriptEditorMode::Wasm => 0,
                        ScriptEditorMode::EcsWasm => 1,
                        ScriptEditorMode::WorldgenSlang => 2,
                    },
                    |this, idx, window, cx| {
                        this.script_editor_mode = match idx {
                            0 => ScriptEditorMode::Wasm,
                            1 => ScriptEditorMode::EcsWasm,
                            _ => ScriptEditorMode::WorldgenSlang,
                        };
                        this.sync_script_editor(window, cx);
                        cx.notify();
                    },
                    cx,
                )),
        )
        .child(div().flex_1().min_h_0().child(render_list_panel(
            "scripts",
            list_title,
            list_count,
            if is_slang {
                "Novo shader Slang"
            } else {
                "Novo script Wasm"
            },
            &app.script_filter_input,
            "Nenhum script corresponde.",
            rows,
            !filter_text.is_empty(),
            |this, window, cx| {
                if this.script_editor_mode == ScriptEditorMode::WorldgenSlang {
                    this.add_new_worldgen_script(true, window, cx);
                } else {
                    this.add_new_script(ScriptLanguage::Rust, window, cx);
                }
            },
            |this, idx, window, cx| {
                if this.script_editor_mode == ScriptEditorMode::WorldgenSlang {
                    this.selected_worldgen_script_index = idx;
                } else {
                    this.selected_script_index = idx;
                }
                this.sync_script_editor(window, cx);
                cx.notify();
            },
            |this, idx, pos, _, cx| {
                if this.script_editor_mode == ScriptEditorMode::WorldgenSlang {
                    this.selected_worldgen_script_index = idx;
                } else {
                    this.selected_script_index = idx;
                }
                this.active_popover = None;
                this.list_context_menu = Some(ListContextMenu {
                    kind: ListCollectionKind::Scripts,
                    index: idx,
                    pos,
                });
                cx.notify();
            },
            cx,
        )));

    let workspace_toolbar = if is_slang {
        render_workspace_toolbar(
            div()
                .flex()
                .flex_row()
                .items_center()
                .w_full()
                .gap(px(SPACE_2))
                .child(div().w(px(200.0)).child(Input::new(&app.script_name_input)))
                .child(
                    Button::new("wg-tpl-biome")
                        .label("Tpl Bioma")
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reset_selected_worldgen_template(true, window, cx);
                        })),
                )
                .child(
                    Button::new("wg-tpl-pipe")
                        .label("Tpl Pipeline")
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reset_selected_worldgen_template(false, window, cx);
                        })),
                )
                .child(div().flex_1())
                .child(
                    Button::new("wg-open-vscode")
                        .label("VS Code")
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_current_script_in_vscode(cx);
                        })),
                )
                .child(
                    Button::new("wg-reload-disk")
                        .label("Recarregar")
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reload_scripts_from_disk_action(window, cx);
                        })),
                )
                .child(
                    Button::new("wg-validate-slang")
                        .label(if app.worldgen_validating {
                            "Validando…"
                        } else {
                            "Validar Slang"
                        })
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.validate_selected_worldgen_slang(cx);
                        })),
                ),
        )
        .into_any_element()
    } else {
        let scripts = if is_ecs {
            &app.project.ecs_scripts
        } else {
            &app.project.scripts
        };
        let lang_idx = scripts
            .get(app.selected_script_index)
            .map(|s| match s.language {
                ScriptLanguage::C => 0,
                ScriptLanguage::Rust => 1,
            })
            .unwrap_or(1);

        render_workspace_toolbar(
            div()
                .flex()
                .flex_row()
                .items_center()
                .w_full()
                .gap(px(SPACE_2))
                .child(div().w(px(180.0)).child(Input::new(&app.script_name_input)))
                .child(render_segmented(
                    "script-lang",
                    &[("c", "C"), ("rs", "Rust")],
                    lang_idx,
                    |this, idx, window, cx| {
                        let scripts = if this.script_editor_mode == ScriptEditorMode::EcsWasm {
                            &mut this.project.ecs_scripts
                        } else {
                            &mut this.project.scripts
                        };
                        if let Some(script) = scripts.get_mut(this.selected_script_index) {
                            script.language = if idx == 0 {
                                ScriptLanguage::C
                            } else {
                                ScriptLanguage::Rust
                            };
                            this.mark_project_dirty();
                            this.sync_script_editor(window, cx);
                            cx.notify();
                        }
                    },
                    cx,
                ))
                .child(
                    Button::new("script-apply-tpl")
                        .label("Template")
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reset_selected_script_template(window, cx);
                        })),
                )
                .child(div().flex_1())
                .child(
                    Button::new("script-open-vscode")
                        .label("VS Code")
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_current_script_in_vscode(cx);
                        })),
                )
                .child(
                    Button::new("script-reload-disk")
                        .label("Recarregar")
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reload_scripts_from_disk_action(window, cx);
                        })),
                )
                .child(
                    Button::new("script-compile-wasm")
                        .label(if app.script_compiling {
                            "Compilando…"
                        } else {
                            "Compilar .wasm"
                        })
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.compile_selected_script(window, cx);
                        })),
                ),
        )
        .into_any_element()
    };

    let (console_title, console_badges, console_log) = if is_slang {
        let log = app
            .project
            .worldgen_scripts
            .get(app.selected_worldgen_script_index)
            .map(|s| s.last_validate_log.clone())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| "Nenhuma validação executada ainda.".to_string());
        ("Console Slang (slangc)".to_string(), None, log)
    } else {
        let scripts = if is_ecs {
            &app.project.ecs_scripts
        } else {
            &app.project.scripts
        };
        let selected = scripts.get(app.selected_script_index);
        let size_label = selected
            .and_then(|s| s.wasm_bytes.as_ref().map(|b| format!("{} bytes", b.len())))
            .unwrap_or_else(|| "não compilado".to_string());
        let exports = selected
            .and_then(|s| s.wasm_bytes.as_deref())
            .and_then(|b| inspect_wasm_exports(b).ok());
        let badges = exports.map(|ex| {
            if is_ecs {
                format!(
                    "memory={} · mod_init={} · mod_run_system={}",
                    ex.has_memory, ex.has_mod_init, ex.has_run_system
                )
            } else {
                format!(
                    "memory={} · mod_on_generate={}",
                    ex.has_memory, ex.has_on_generate
                )
            }
        });
        let log = selected
            .map(|s| s.last_compile_log.clone())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| {
                "Clique em 'Compilar .wasm' para gerar o módulo WebAssembly.".to_string()
            });
        (format!("Console de Compilação ({})", size_label), badges, log)
    };

    let dock_header_controls = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_2))
        .when_some(console_badges, |el, text| {
            el.child(div().text_xs().text_color(studio_info()).child(text))
        });

    let dock_body = div()
        .id("script-console-scroll")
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
                .child(console_log),
        );

    let mut root = div()
        .flex()
        .flex_row()
        .size_full()
        .overflow_hidden()
        .child(nav_panel)
        .child(render_vertical_resize_handle(
            "scripts-nav-resize",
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
                .child(workspace_toolbar)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .bg(studio_field())
                        .font_family(mono.clone())
                        .child(Editor::new(&app.script_code_editor).h(relative(1.0)).w_full()),
                )
                .child(render_bottom_dock(
                    "scripts-console",
                    &console_title,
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
        let inspector_body = if is_slang {
            render_slang_inspector(app, cx).into_any_element()
        } else {
            render_wasm_inspector(app, mono, cx).into_any_element()
        };

        root = root
            .child(render_vertical_resize_handle(
                "scripts-inspector-resize",
                |this, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("scripts-inspector-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .child(inspector_body),
            );
    }

    root
}

fn render_wasm_inspector(
    app: &mut VoxModStudioApp,
    mono: SharedString,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let selected_script = app.project.scripts.get(app.selected_script_index).cloned();
    let linked_structure = selected_script.as_ref().and_then(|script| {
        let canonical = format!("{}:{}", app.project.manifest.id, script.name);
        app.project
            .procedural_structures
            .iter()
            .find(|s| s.handler == canonical || s.handler == script.name)
            .cloned()
    });

    let struct_collapsed = app.is_section_collapsed("script-proc-struct");
    let abi_collapsed = app.is_section_collapsed("script-abi-ref");

    div()
        .flex()
        .flex_col()
        .w_full()
        .child(render_ide_project_section(app, cx))
        .child(render_inspector_section(
            "script-proc-struct",
            "Estrutura Procedural",
            struct_collapsed,
            |this, _, cx| this.toggle_section("script-proc-struct", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .when_some(linked_structure, |el, st| {
                    el.child(
                        div()
                            .p(px(SPACE_2))
                            .rounded(px(RADIUS_CONTROL))
                            .bg(studio_raised())
                            .border_1()
                            .border_color(studio_border())
                            .flex()
                            .flex_col()
                            .gap(px(SPACE_1))
                            .child(div().text_xs().text_color(studio_text()).child(st.name))
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .text_color(studio_muted())
                                    .child(format!("Handler: {}", st.handler)),
                            ),
                    )
                })
                .child(
                    Button::new("link-procedural-structure")
                        .label("Vincular Estrutura Procedural")
                        .h(px(28.0))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.link_selected_script_to_procedural_structure(cx);
                        })),
                ),
            cx,
        ))
        .child(render_inspector_section(
            "script-abi-ref",
            "Referência ABI \"env\"",
            abi_collapsed,
            |this, _, cx| this.toggle_section("script-abi-ref", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_1))
                .text_xs()
                .font_family(mono)
                .text_color(studio_muted())
                .child("set_voxel(x, y, z, block_id)")
                .child("get_voxel(x, y, z) -> u32")
                .child("emit_voxel(x, y, z, block_id)")
                .child("resolve_block(name_ptr, len) -> u32")
                .child("rand_u32() -> u32")
                .child("log(msg_ptr, len)"),
            cx,
        ))
}

fn render_slang_inspector(
    app: &mut VoxModStudioApp,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let selected_wg = app
        .project
        .worldgen_scripts
        .get(app.selected_worldgen_script_index)
        .cloned();
    let detected = selected_wg
        .as_ref()
        .map(|s| extract_slang_implementations(&s.source))
        .unwrap_or_default();
    let default_gen = app
        .project
        .manifest
        .worldgen
        .as_ref()
        .and_then(|w| w.default_biome_generator.clone());

    let structs_collapsed = app.is_section_collapsed("slang-structs");
    let api_collapsed = app.is_section_collapsed("slang-api-ref");

    div()
        .flex()
        .flex_col()
        .w_full()
        .child(render_ide_project_section(app, cx))
        .child(render_inspector_section(
            "slang-structs",
            "Structs Detectados",
            structs_collapsed,
            |this, _, cx| this.toggle_section("slang-structs", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .when_some(default_gen, |el, gen_name| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(studio_ok())
                            .child(format!("Gerador padrão: {}", gen_name)),
                    )
                })
                .children(detected.0.into_iter().map(|name| {
                    let name_for_btn = name.clone();
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(SPACE_2))
                        .child(div().text_xs().text_color(studio_text()).child(name))
                        .child(
                            Button::new(SharedString::from(format!("set-default-gen-{}", name_for_btn)))
                                .label("Padrão")
                                .h(px(24.0))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let wg = this
                                        .project
                                        .manifest
                                        .worldgen
                                        .get_or_insert_with(WorldgenConfig::default);
                                    wg.default_biome_generator = Some(name_for_btn.clone());
                                    this.mark_project_dirty();
                                    this.sync_inputs(window, cx);
                                    this.status_message =
                                        format!("Gerador padrão: {}", name_for_btn);
                                    cx.notify();
                                })),
                        )
                }))
                .children(detected.1.into_iter().map(|name| {
                    let name_for_btn = name.clone();
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(SPACE_2))
                        .child(div().text_xs().text_color(studio_text()).child(name))
                        .child(
                            Button::new(SharedString::from(format!("set-pipe-{}", name_for_btn)))
                                .label("Ativar")
                                .h(px(24.0))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let wg = this
                                        .project
                                        .manifest
                                        .worldgen
                                        .get_or_insert_with(WorldgenConfig::default);
                                    wg.pipeline = Some(name_for_btn.clone());
                                    this.mark_project_dirty();
                                    this.sync_inputs(window, cx);
                                    this.status_message =
                                        format!("Pipeline ativo: {}", name_for_btn);
                                    cx.notify();
                                })),
                        )
                })),
            cx,
        ))
        .child(render_inspector_section(
            "slang-api-ref",
            "Referência worldgen_api",
            api_collapsed,
            |this, _, cx| this.toggle_section("slang-api-ref", cx),
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_1))
                .text_xs()
                .text_color(studio_muted())
                .child("IBiomeGenerator: height_at(ctx) -> float")
                .child("IWorldPipeline: sample_column(ctx) -> ColumnSample"),
            cx,
        ))
}

fn render_ide_project_section(
    app: &mut VoxModStudioApp,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let (ide_lang, _) = app.current_ide_language_and_target();
    let collapsed = app.is_section_collapsed("script-ide-project");
    let project_path = app
        .last_ide_project_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| format!(".vox-projects/{}", ide_lang.dir_name()));

    render_inspector_section(
        "script-ide-project",
        "Projeto Externo (VS Code)",
        collapsed,
        |this, _, cx| this.toggle_section("script-ide-project", cx),
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .child(
                div()
                    .text_xs()
                    .text_color(studio_text())
                    .child(ide_lang.display_name()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(studio_muted())
                    .truncate()
                    .child(project_path),
            )
            .child(
                Button::new("ide-open-vscode")
                    .label("Abrir no VS Code")
                    .h(px(28.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_current_script_in_vscode(cx);
                    })),
            )
            .child(
                Button::new("ide-regen-project")
                    .label("Atualizar Projeto")
                    .h(px(28.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.regenerate_current_ide_project(cx);
                    })),
            )
            .child(
                Button::new("ide-reload-disk")
                    .label("Recarregar do Disco")
                    .h(px(28.0))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.reload_scripts_from_disk_action(window, cx);
                    })),
            )
            .child(
                Button::new("scr-open-sdk-docs")
                    .label("Documentação SDK")
                    .h(px(28.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let section = match this.script_editor_mode {
                            ScriptEditorMode::EcsWasm => crate::docs_launcher::SdkDocSection::Ecs,
                            ScriptEditorMode::Wasm => crate::docs_launcher::SdkDocSection::Structures,
                            ScriptEditorMode::WorldgenSlang => crate::docs_launcher::SdkDocSection::Worldgen,
                        };
                        this.open_sdk_docs(section, cx);
                    })),
            ),
        cx,
    )
}
