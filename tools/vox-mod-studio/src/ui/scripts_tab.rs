use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Editor, Input};
use gpui_kit::component::label::Label;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::*;

use crate::model::ScriptLanguage;
use crate::ui::app_shell::VoxModStudioApp;
use crate::wasm_compiler::inspect_wasm_exports;

pub fn render_scripts_tab(
    app: &mut VoxModStudioApp,
    _window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let border_color = cx.theme().border;
    let secondary_bg = cx.theme().secondary;
    let muted_fg = cx.theme().muted_foreground;
    let primary_fg = cx.theme().primary;

    let filter_text = app.script_filter_input.read(cx).value().to_lowercase();
    let selected_index = app.selected_script_index;
    let scripts_snapshot: Vec<(usize, String, ScriptLanguage, bool)> = app
        .project
        .scripts
        .iter()
        .enumerate()
        .filter(|(_, script)| {
            filter_text.is_empty() || script.name.to_lowercase().contains(&filter_text)
        })
        .map(|(index, script)| {
            (
                index,
                script.name.clone(),
                script.language,
                script.wasm_bytes.is_some(),
            )
        })
        .collect();

    let selected_script = app.project.scripts.get(selected_index).cloned();
    let is_compiling = app.script_compiling;

    let linked_structure = selected_script.as_ref().and_then(|script| {
        let canonical = format!("{}:{}", app.project.manifest.id, script.name);
        app.project
            .procedural_structures
            .iter()
            .find(|structure| structure.handler == canonical || structure.handler == script.name)
            .cloned()
    });

    let export_badges = selected_script
        .as_ref()
        .and_then(|script| script.wasm_bytes.as_deref())
        .and_then(|bytes| inspect_wasm_exports(bytes).ok());

    div()
        .flex()
        .flex_1()
        .size_full()
        .min_h_0()
        .gap_3()
        .p_3()
        .child(
            div()
                .w(px(240.0))
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(border_color)
                .bg(secondary_bg)
                .child(Label::new("Scripts Wasm").text_sm())
                .child(Input::new(&app.script_filter_input).small())
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(
                            Button::new("add-script-c")
                                .label("+ C")
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_new_script(ScriptLanguage::C, window, cx);
                                })),
                        )
                        .child(
                            Button::new("add-script-rs")
                                .label("+ Rust")
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_new_script(ScriptLanguage::Rust, window, cx);
                                })),
                        )
                        .child(
                            Button::new("dup-script")
                                .label("Dup")
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.duplicate_selected_script(window, cx);
                                })),
                        )
                        .child(
                            Button::new("del-script")
                                .label("X")
                                .small()
                                .danger()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.remove_selected_script(window, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .id("scripts-list-scroll")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .gap_1()
                        .children(scripts_snapshot.into_iter().map(
                            |(index, name, language, has_wasm)| {
                                let is_selected = index == selected_index;
                                let status_tag = if has_wasm { "WASM" } else { "SRC" };
                                let label =
                                    format!("[{}] {} ({})", language.badge(), name, status_tag);
                                let button = Button::new(("select-script", index))
                                    .label(label)
                                    .small()
                                    .w_full()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.select_script(index, window, cx);
                                    }));
                                if is_selected {
                                    button.primary()
                                } else {
                                    button.ghost()
                                }
                            },
                        )),
                ),
        )
        .child(if let Some(script) = selected_script.clone() {
            let wasm_size_label = script
                .wasm_bytes
                .as_ref()
                .map(|bytes| format!("{} bytes", bytes.len()))
                .unwrap_or_else(|| "nao compilado".to_string());
            let compile_log_text = if script.last_compile_log.is_empty() {
                "Clique em 'Compilar .wasm' para gerar o modulo WebAssembly.".to_string()
            } else {
                script.last_compile_log.clone()
            };

            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(border_color)
                        .bg(secondary_bg)
                        .child(div().w(px(180.0)).child(Input::new(&app.script_name_input).small()))
                        .child({
                            let button = Button::new("script-lang-c")
                                .label("C")
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.set_selected_script_language(ScriptLanguage::C, window, cx);
                                }));
                            if script.language == ScriptLanguage::C {
                                button.primary()
                            } else {
                                button.ghost()
                            }
                        })
                        .child({
                            let button = Button::new("script-lang-rust")
                                .label("Rust")
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.set_selected_script_language(
                                        ScriptLanguage::Rust,
                                        window,
                                        cx,
                                    );
                                }));
                            if script.language == ScriptLanguage::Rust {
                                button.primary()
                            } else {
                                button.ghost()
                            }
                        })
                        .child(
                            Button::new("script-insert-template")
                                .label("Template")
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reset_selected_script_template(window, cx);
                                })),
                        )
                        .child(
                            Button::new("script-compile-wasm")
                                .label(if is_compiling {
                                    "Compilando..."
                                } else {
                                    "Compilar .wasm"
                                })
                                .small()
                                .primary()
                                .disabled(is_compiling)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.compile_selected_script(window, cx);
                                })),
                        )
                        .child(
                            Button::new("script-save-edits")
                                .label("Salvar")
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.save_script_edits(cx);
                                })),
                        )
                        .child(
                            Button::new("script-discard-edits")
                                .label("Descartar")
                                .small()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.discard_script_edits(window, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .rounded_md()
                        .border_1()
                        .border_color(border_color)
                        .overflow_hidden()
                        .child(
                            Editor::new(&app.script_code_editor)
                                .h(relative(1.0))
                                .w_full()
                                .flex_1(),
                        ),
                )
                .child(
                    div()
                        .h(px(120.0))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(border_color)
                        .bg(secondary_bg)
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .child(
                                    Label::new(format!("Console de Compilacao ({})", wasm_size_label))
                                        .text_xs(),
                                )
                                .child(
                                    Label::new(
                                        export_badges
                                            .as_ref()
                                            .map(|summary| {
                                                format!(
                                                    "memory={} | generate={} | event={} | unload={}",
                                                    if summary.has_memory { "OK" } else { "NO" },
                                                    if summary.has_on_generate { "OK" } else { "-" },
                                                    if summary.has_on_event { "OK" } else { "-" },
                                                    if summary.has_on_unload { "OK" } else { "-" }
                                                )
                                            })
                                            .unwrap_or_else(|| "Sem exports Wasm".to_string()),
                                    )
                                    .text_xs()
                                    .text_color(primary_fg),
                                ),
                        )
                        .child(
                            div()
                                .id("script-console-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(Label::new(compile_log_text).text_xs().text_color(muted_fg)),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .border_1()
                .border_color(border_color)
                .bg(secondary_bg)
                .child(
                    Label::new("Nenhum script selecionado. Clique em '+ C' ou '+ Rust' para criar um script Wasm.")
                        .text_sm()
                        .text_color(muted_fg),
                )
                .into_any_element()
        })
        .child(
            div()
                .w(px(270.0))
                .flex()
                .flex_col()
                .gap_3()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(border_color)
                .bg(secondary_bg)
                .child(Label::new("Estrutura Procedural").text_sm())
                .child(if let Some(script) = selected_script {
                    let canonical_handler = format!("{}:{}", app.project.manifest.id, script.name);
                    if let Some(structure) = linked_structure {
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(Label::new(format!("Nome: {}", structure.name)).text_xs())
                            .child(Label::new(format!("Handler: {}", structure.handler)).text_xs().text_color(muted_fg))
                            .child(
                                Label::new(format!(
                                    "Extents: {}x{}x{}",
                                    structure.max_extents[0],
                                    structure.max_extents[1],
                                    structure.max_extents[2]
                                ))
                                .text_xs()
                                .text_color(muted_fg),
                            )
                            .child(
                                Label::new(format!(
                                    "Paleta: {} | Params: {}",
                                    structure.palette.len(),
                                    structure.params.len()
                                ))
                                .text_xs()
                                .text_color(muted_fg),
                            )
                            .child(
                                Label::new("Disponivel na aba Biomas para spawn procedural.")
                                    .text_xs()
                                    .text_color(primary_fg),
                            )
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                Label::new(format!(
                                    "Handler disponivel: {}",
                                    canonical_handler
                                ))
                                .text_xs()
                                .text_color(muted_fg),
                            )
                            .child(
                                Button::new("link-procedural-structure")
                                    .label("Vincular Estrutura Procedural")
                                    .small()
                                    .primary()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.link_selected_script_to_procedural_structure(cx);
                                    })),
                            )
                            .into_any_element()
                    }
                } else {
                    Label::new("Selecione um script para vincular.")
                        .text_xs()
                        .text_color(muted_fg)
                        .into_any_element()
                })
                .child(Label::new("Referencia ABI \"env\"").text_sm())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(Label::new("Exports do Mod:").text_xs())
                        .child(
                            Label::new("• mod_on_generate(seed, yaw, x, y, z)")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• mod_on_event(kind, x, y, z, old, new)")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• mod_on_unload(x, y, z)")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(Label::new("Imports do Host:").text_xs())
                        .child(
                            Label::new("• host_palette_block(ptr, len) -> u32")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• host_block_id(ptr, len) -> u32")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• host_get_voxel(x, y, z) -> u32")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• host_param(ptr, len, default) -> f32")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• host_emit_voxel(x, y, z, block_id)")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• host_emit_voxels_batch(ptr, count)")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• host_set_world_voxel(x, y, z, id)")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• host_schedule_tick(delay_ms)")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("• host_log(level, ptr, len)")
                                .text_xs()
                                .text_color(muted_fg),
                        )
                        .child(
                            Label::new("EmittedVoxel (16 B): i32 x,y,z + u16 id + u16 pad")
                                .text_xs()
                                .text_color(primary_fg),
                        ),
                ),
        )
}
