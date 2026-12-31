use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;
use vox_vpack::audio::{
    AUDIO_LAYERS_PER_RESOURCE, AudioCategory, AudioEventKind, AudioTargetDomain, MODAL_MODE_LIMIT,
};

use crate::audio_fields::{
    AUDIO_NUMBERS, AudioNumberScope, audio_category_label, audio_event_label, audio_numbers_of,
};
use crate::audio_model::{AudioAsset, AudioAssetKind, PatchPresetKind};
use crate::ui::app_shell::{NumberFieldTarget, VoxModStudioApp};
use crate::ui::app_shell_audio::AudioChoiceTarget;
use crate::ui::controls::{
    render_error_text, render_icon_button, render_inspector_section, render_number_field,
    render_segmented,
};
use crate::ui::folder_list::{folder_popover, popover_title};
use crate::ui::theme::{
    CONTROL_HEIGHT, RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, studio_border, studio_raised,
    studio_raised_hover, studio_selection_bg, studio_text,
};
use crate::ui::wfc_inspector::{render_help, render_labeled};

const SELECTION_OPTIONS: [(&str, &str); 3] = [
    ("random", "Sorteia"),
    ("sequence", "Em ordem"),
    ("all", "Todas juntas"),
];
const BLEND_OPTIONS: [(&str, &str); 2] = [("replace", "Substitui"), ("add", "Soma")];
const CONDITION_OPTIONS: [(&str, &str); 3] = [("any", "Tanto faz"), ("yes", "Sim"), ("no", "Não")];
const PATCH_OPTIONS: [(&str, &str); 3] = [
    ("modal", "Batida"),
    ("noise", "Ruído"),
    ("granular", "Grãos"),
];
const NOISE_COLOR_OPTIONS: [(&str, &str); 3] =
    [("white", "Branco"), ("pink", "Rosa"), ("brown", "Marrom")];
const CHOICE_LIST_HEIGHT: f32 = 280.0;

pub(crate) fn render_audio_form(
    app: &VoxModStudioApp,
    asset: &AudioAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    if let Err(message) = asset.document() {
        return form_column()
            .p(px(SPACE_3))
            .child(render_error_text(&format!(
                "O arquivo não pôde ser lido: {message}"
            )))
            .child(render_help(format!(
                "Corrija {} em um editor de texto e recarregue o mod.",
                asset.relative_path()
            )))
            .into_any_element();
    }
    let form = div().flex().flex_col().child(
        form_column()
            .p(px(SPACE_3))
            .child(render_labeled(
                "Nome",
                Input::new(&app.audio_editor.name_input),
            ))
            .when_some(app.audio_editor.name_error.as_deref(), |column, message| {
                column.child(render_error_text(message))
            })
            .child(render_help(
                "Use pasta/nome para agrupar os arquivos do mod.",
            )),
    );
    match asset.kind() {
        AudioAssetKind::Event => form
            .child(render_event_section(app, asset, cx))
            .child(render_layers_section(app, asset, cx))
            .child(render_numbers_section(
                app,
                "audio-event-sound",
                "Como toca",
                AudioNumberScope::Event,
                cx,
            )),
        AudioAssetKind::Material => form
            .child(render_material_blocks_section(app, asset, cx))
            .child(render_numbers_section(
                app,
                "audio-material-acoustics",
                "Acústica",
                AudioNumberScope::Material,
                cx,
            )),
        AudioAssetKind::Zone => form
            .child(render_zone_match_section(app, asset, cx))
            .child(render_layers_section(app, asset, cx))
            .child(render_zone_mix_section(app, asset, cx)),
        AudioAssetKind::Patch => form.child(render_patch_section(app, asset, cx)),
    }
    .into_any_element()
}

pub(crate) fn render_audio_choice_popover(
    app: &VoxModStudioApp,
    target: AudioChoiceTarget,
    pos: Point<Pixels>,
    window: &Window,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let query = app
        .audio_editor
        .choice_input
        .read(cx)
        .value()
        .to_lowercase();
    let choices: Vec<_> = app
        .audio_choices(target)
        .into_iter()
        .filter(|(_, label)| query.is_empty() || label.to_lowercase().contains(&query))
        .collect();
    let is_empty = choices.is_empty();
    folder_popover("audio-choice-popover", pos, window)
        .gap(px(SPACE_1))
        .child(popover_title("Escolher".to_string()))
        .child(Input::new(&app.audio_editor.choice_input))
        .child(
            div()
                .id("audio-choice-list")
                .flex()
                .flex_col()
                .max_h(px(CHOICE_LIST_HEIGHT))
                .overflow_y_scroll()
                .when(is_empty, |list| {
                    list.child(render_help(
                        "Nada encontrado. Mude a pesquisa ou crie o item antes.",
                    ))
                })
                .children(
                    choices
                        .into_iter()
                        .enumerate()
                        .map(|(position, (choice, label))| {
                            div()
                                .id(("audio-choice", position))
                                .flex_none()
                                .px(px(SPACE_2))
                                .py(px(SPACE_1))
                                .rounded(px(RADIUS_CONTROL))
                                .cursor_pointer()
                                .hover(|style| style.bg(studio_raised_hover()))
                                .text_xs()
                                .text_color(studio_text())
                                .truncate()
                                .child(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.choose_audio_option(target, choice.clone(), cx);
                                }))
                        }),
                ),
        )
        .into_any_element()
}

pub(crate) fn render_audio_numbers(
    app: &VoxModStudioApp,
    scope: AudioNumberScope,
    cx: &mut Context<VoxModStudioApp>,
) -> Vec<AnyElement> {
    audio_numbers_of(scope)
        .map(|(number, _)| render_audio_number(app, number, cx))
        .collect()
}

pub(crate) fn render_choice_button(
    id: &str,
    label: &str,
    target: AudioChoiceTarget,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    Button::new(SharedString::from(id.to_string()))
        .label(label.to_string())
        .h(px(CONTROL_HEIGHT))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_audio_choice(target, window, cx);
        }))
        .into_any_element()
}

pub(crate) fn render_audio_section(
    app: &VoxModStudioApp,
    id: &'static str,
    title: &str,
    content: impl IntoElement,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    render_inspector_section(
        id,
        title,
        app.is_section_collapsed(id),
        move |this: &mut VoxModStudioApp, _, cx| this.toggle_section(id, cx),
        content,
        cx,
    )
    .into_any_element()
}

pub(crate) fn render_selectable_row(
    id: String,
    is_selected: bool,
    on_select: impl Fn(&mut VoxModStudioApp, &mut Context<VoxModStudioApp>) + 'static,
    label: String,
    actions: Vec<AnyElement>,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_1))
        .child(
            div()
                .id(SharedString::from(id))
                .flex_1()
                .min_w_0()
                .px(px(SPACE_2))
                .py(px(SPACE_1))
                .rounded(px(RADIUS_CONTROL))
                .cursor_pointer()
                .hover(|style| style.bg(studio_raised_hover()))
                .when(is_selected, |row| row.bg(studio_selection_bg()))
                .text_xs()
                .text_color(studio_text())
                .truncate()
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| on_select(this, cx))),
        )
        .children(actions)
        .into_any_element()
}

pub(crate) fn form_column() -> Div {
    div().flex().flex_col().gap(px(SPACE_2))
}

fn render_event_section(
    app: &VoxModStudioApp,
    asset: &AudioAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let event = asset.text("/event").unwrap_or_default();
    let kind = AudioEventKind::from_name(event);
    let event_text = kind.map_or_else(
        || format!("Só pelo nome ({event})"),
        |kind| audio_event_label(kind).to_string(),
    );
    let domain = kind.map_or(AudioTargetDomain::None, AudioEventKind::target_domain);
    let mut content = form_column().child(render_labeled(
        "Toca quando",
        render_choice_button(
            "audio-event-kind",
            &event_text,
            AudioChoiceTarget::EventKind,
            cx,
        ),
    ));
    if domain == AudioTargetDomain::None {
        content = content.child(render_help(if kind.is_some() {
            "Este acontecimento não tem alvo."
        } else {
            "Toca quando uma zona, uma caixa de som, um marcador ou um script pede."
        }));
    } else {
        let (title, add_label) = match domain {
            AudioTargetDomain::Block => ("Blocos e tags", "Adicionar bloco ou #tag"),
            AudioTargetDomain::Mob => ("Mobs", "Adicionar mob"),
            AudioTargetDomain::Fluid | AudioTargetDomain::None => ("Fluidos", "Adicionar fluido"),
        };
        content = content
            .child(render_labeled(
                title,
                render_audio_chips(asset, "/targets", "Todos (som padrão)", cx),
            ))
            .child(render_choice_button(
                "audio-event-target",
                add_label,
                AudioChoiceTarget::EventTarget,
                cx,
            ));
    }
    content = content.child(render_category(asset, AudioCategory::Effects, cx));
    render_audio_section(app, "audio-event-trigger", "Quando toca", content, cx)
}

fn render_layers_section(
    app: &VoxModStudioApp,
    asset: &AudioAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let is_zone = asset.kind() == AudioAssetKind::Zone;
    let count = asset.item_count("/layers");
    let selected = app.audio_editor.selected_layer;
    let mut content = form_column();
    if !is_zone {
        content = content.child(render_labeled(
            "Com várias camadas",
            render_audio_options(
                asset,
                "audio-selection",
                "/selection",
                &SELECTION_OPTIONS,
                cx,
            ),
        ));
    }
    for layer in 0..count {
        let source = asset
            .text(&format!("/layers/{layer}/asset"))
            .map(|name| format!("Amostra · {name}"))
            .or_else(|| {
                asset
                    .text(&format!("/layers/{layer}/patch"))
                    .map(|name| format!("Gerado · {name}"))
            })
            .unwrap_or_else(|| "Sem som: escolha um".to_string());
        let can_remove = is_zone || count > 1;
        let mut actions = vec![
            render_icon_button(
                &format!("audio-layer-source-{layer}"),
                IconName::RefreshCw,
                "Trocar o som desta camada",
                false,
                true,
                move |this: &mut VoxModStudioApp, window, cx| {
                    this.open_audio_choice(AudioChoiceTarget::LayerSource(layer), window, cx);
                },
                cx,
            )
            .into_any_element(),
        ];
        if can_remove {
            actions.push(render_remove_button(
                format!("audio-layer-remove-{layer}"),
                format!("/layers/{layer}"),
                cx,
            ));
        }
        content = content.child(render_selectable_row(
            format!("audio-layer-{layer}"),
            layer == selected,
            move |this, cx| {
                this.audio_editor.selected_layer = layer;
                cx.notify();
            },
            source,
            actions,
            cx,
        ));
    }
    if count < AUDIO_LAYERS_PER_RESOURCE {
        content = content.child(render_choice_button(
            "audio-layer-add",
            "Adicionar camada",
            AudioChoiceTarget::NewLayer,
            cx,
        ));
    }
    if selected < count {
        let scope = if is_zone {
            AudioNumberScope::ZoneLayer
        } else {
            AudioNumberScope::EventLayer
        };
        content = content.children(render_audio_numbers(app, scope, cx));
        if is_zone {
            let interval = format!("/layers/{selected}/interval_seconds");
            let has_interval = asset.value(&interval).is_some();
            content = content.child(render_optional_value(
                "audio-layer-interval",
                "Toca de tempos em tempos",
                has_interval,
                interval,
                json!([6, 20]),
                cx,
            ));
            if has_interval {
                content = content.children(render_audio_numbers(
                    app,
                    AudioNumberScope::ZoneLayerInterval,
                    cx,
                ));
            }
            let hours = format!("/layers/{selected}/time_of_day");
            let has_hours = asset.value(&hours).is_some();
            content = content.child(render_optional_value(
                "audio-layer-hours",
                "Só em parte do dia",
                has_hours,
                hours,
                json!({ "from": 0.25, "to": 0.75 }),
                cx,
            ));
            if has_hours {
                content = content.children(render_audio_numbers(
                    app,
                    AudioNumberScope::ZoneLayerTime,
                    cx,
                ));
            }
        }
    }
    render_audio_section(app, "audio-layers", "Camadas", content, cx)
}

fn render_numbers_section(
    app: &VoxModStudioApp,
    id: &'static str,
    title: &str,
    scope: AudioNumberScope,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let content = form_column().children(render_audio_numbers(app, scope, cx));
    render_audio_section(app, id, title, content, cx)
}

fn render_material_blocks_section(
    app: &VoxModStudioApp,
    asset: &AudioAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let content = form_column()
        .child(render_audio_chips(
            asset,
            "/blocks",
            "Nenhum: adicione um bloco",
            cx,
        ))
        .child(render_choice_button(
            "audio-material-block",
            "Adicionar bloco ou #tag",
            AudioChoiceTarget::MaterialBlock,
            cx,
        ))
        .child(render_help(
            "O material define o eco e o quanto do som passa por estes blocos.",
        ));
    render_audio_section(app, "audio-material-blocks", "Blocos", content, cx)
}

fn render_zone_match_section(
    app: &VoxModStudioApp,
    asset: &AudioAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let is_trigger_only = asset
        .value("/match/trigger_only")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let mut content = form_column().child(
        Checkbox::new("audio-zone-trigger-only")
            .label("Só dentro de caixas de som")
            .checked(is_trigger_only)
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                let is_trigger_only = *checked;
                this.edit_selected_audio(cx, |asset| {
                    if is_trigger_only {
                        asset.set("/match/trigger_only", json!(true));
                    } else {
                        asset.remove("/match/trigger_only");
                    }
                });
            })),
    );
    if is_trigger_only {
        content = content.child(render_help(
            "Escolha esta zona em uma caixa de som, na aba Estruturas.",
        ));
        return render_audio_section(app, "audio-zone-match", "Onde toca", content, cx);
    }
    let has_hours = asset.value("/match/time_of_day").is_some();
    content = content
        .child(render_labeled(
            "Biomas",
            render_audio_chips(asset, "/match/biomes", "Qualquer um", cx),
        ))
        .child(render_choice_button(
            "audio-zone-biome",
            "Adicionar bioma",
            AudioChoiceTarget::ZoneBiome,
            cx,
        ))
        .child(render_labeled(
            "Estruturas",
            render_audio_chips(asset, "/match/structures", "Qualquer lugar", cx),
        ))
        .child(render_choice_button(
            "audio-zone-structure",
            "Adicionar estrutura",
            AudioChoiceTarget::ZoneStructure,
            cx,
        ))
        .child(render_labeled(
            "Debaixo da terra",
            render_condition(asset, "audio-zone-underground", "/match/underground", cx),
        ))
        .child(render_labeled(
            "Debaixo d'água",
            render_condition(asset, "audio-zone-underwater", "/match/underwater", cx),
        ))
        .child(render_optional_value(
            "audio-zone-hours",
            "Só em parte do dia",
            has_hours,
            "/match/time_of_day".to_string(),
            json!({ "from": 0.25, "to": 0.75 }),
            cx,
        ));
    if has_hours {
        content = content
            .children(render_audio_numbers(app, AudioNumberScope::ZoneTime, cx))
            .child(render_help(
                "0,25 é o nascer do sol, 0,5 o meio-dia e 0,75 o pôr do sol.",
            ));
    }
    render_audio_section(app, "audio-zone-match", "Onde toca", content, cx)
}

fn render_zone_mix_section(
    app: &VoxModStudioApp,
    asset: &AudioAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let content = form_column()
        .child(render_labeled(
            "Com zonas de prioridade menor",
            render_audio_options(asset, "audio-zone-blend", "/blend", &BLEND_OPTIONS, cx),
        ))
        .children(render_audio_numbers(app, AudioNumberScope::Zone, cx))
        .child(render_category(asset, AudioCategory::Ambience, cx))
        .children(
            [("Som ao entrar", "/on_enter"), ("Som ao sair", "/on_exit")].map(
                |(label, pointer)| {
                    render_labeled(
                        label,
                        render_choice_button(
                            &format!("audio-zone{pointer}"),
                            asset.text(pointer).unwrap_or("Nenhum som"),
                            AudioChoiceTarget::ZoneSound(pointer),
                            cx,
                        ),
                    )
                    .into_any_element()
                },
            ),
        );
    render_audio_section(app, "audio-zone-mix", "Mistura", content, cx)
}

fn render_patch_section(
    app: &VoxModStudioApp,
    asset: &AudioAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let kind = asset.text("/kind").unwrap_or("modal");
    let selected_mode = app.audio_editor.selected_mode;
    let mut content = form_column().child(render_segmented(
        "audio-patch-kind",
        &PATCH_OPTIONS,
        option_position(&PATCH_OPTIONS, kind),
        |this: &mut VoxModStudioApp, index, _, cx| {
            let preset = PatchPresetKind::ALL[index];
            this.restructure_selected_audio(cx, |asset| {
                if asset.text("/kind") != Some(preset.kind_name()) {
                    asset.set("", preset.document());
                }
            });
        },
        cx,
    ));
    let scope = match kind {
        "noise" => {
            content = content.child(render_labeled(
                "Tipo de ruído",
                render_audio_options(
                    asset,
                    "audio-noise-color",
                    "/color",
                    &NOISE_COLOR_OPTIONS,
                    cx,
                ),
            ));
            AudioNumberScope::Noise
        }
        "granular" => AudioNumberScope::Granular,
        _ => {
            let count = asset.item_count("/modes");
            for mode in 0..count {
                let frequency = asset
                    .number(&format!("/modes/{mode}/frequency"))
                    .unwrap_or_default();
                let mut actions = Vec::new();
                if count > 1 {
                    actions.push(render_remove_button(
                        format!("audio-mode-remove-{mode}"),
                        format!("/modes/{mode}"),
                        cx,
                    ));
                }
                content = content.child(render_selectable_row(
                    format!("audio-mode-{mode}"),
                    mode == selected_mode,
                    move |this, cx| {
                        this.audio_editor.selected_mode = mode;
                        cx.notify();
                    },
                    format!("Tom {} · {frequency:.0} Hz", mode + 1),
                    actions,
                    cx,
                ));
            }
            content = content.child(
                Button::new("audio-mode-add")
                    .label("Adicionar tom")
                    .h(px(CONTROL_HEIGHT))
                    .disabled(count >= MODAL_MODE_LIMIT)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.restructure_selected_audio(cx, |asset| {
                            asset.push(
                                "/modes",
                                json!({ "frequency": 440, "decay_seconds": 0.1, "gain": 0.3 }),
                            );
                        });
                    })),
            );
            if selected_mode < count {
                content =
                    content.children(render_audio_numbers(app, AudioNumberScope::ModalMode, cx));
            }
            AudioNumberScope::Modal
        }
    };
    content = content.children(render_audio_numbers(app, scope, cx));
    render_audio_section(app, "audio-patch", "Som gerado", content, cx)
}

fn render_audio_number(
    app: &VoxModStudioApp,
    number: usize,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let target = NumberFieldTarget::Audio(number);
    render_number_field(
        &format!("audio-number-{number}"),
        AUDIO_NUMBERS[number].label,
        app.audio_editor.number(number),
        move |this: &mut VoxModStudioApp, start_x, _, _| {
            this.start_number_field_scrub(target, start_x);
        },
        move |this, position, window, cx| {
            this.open_number_field_config(target, position, window, cx);
        },
        cx,
    )
    .into_any_element()
}

fn render_category(
    asset: &AudioAsset,
    fallback: AudioCategory,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let name = asset.text("/category").unwrap_or(fallback.name());
    let label = AudioCategory::ALL
        .into_iter()
        .find(|category| category.name() == name)
        .map_or(name, |category| audio_category_label(category));
    render_labeled(
        "Volume controlado por",
        render_choice_button("audio-category", label, AudioChoiceTarget::Category, cx),
    )
    .into_any_element()
}

fn render_audio_options(
    asset: &AudioAsset,
    id: &str,
    pointer: &'static str,
    options: &'static [(&'static str, &'static str)],
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let current = asset.text(pointer).unwrap_or(match pointer {
        "/color" => "pink",
        _ => options[0].0,
    });
    render_segmented(
        id,
        options,
        option_position(options, current),
        move |this: &mut VoxModStudioApp, index, _, cx| {
            this.edit_selected_audio(cx, |asset| asset.set(pointer, json!(options[index].0)));
        },
        cx,
    )
    .into_any_element()
}

fn render_condition(
    asset: &AudioAsset,
    id: &str,
    pointer: &'static str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let active = match asset.value(pointer).and_then(serde_json::Value::as_bool) {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    };
    render_segmented(
        id,
        &CONDITION_OPTIONS,
        active,
        move |this: &mut VoxModStudioApp, index, _, cx| {
            this.edit_selected_audio(cx, |asset| match index {
                0 => asset.remove(pointer),
                _ => asset.set(pointer, json!(index == 1)),
            });
        },
        cx,
    )
    .into_any_element()
}

fn render_optional_value(
    id: &'static str,
    label: &'static str,
    is_present: bool,
    pointer: String,
    initial: serde_json::Value,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    Checkbox::new(id)
        .label(label)
        .checked(is_present)
        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
            let is_wanted = *checked;
            this.restructure_selected_audio(cx, |asset| {
                if is_wanted {
                    asset.set(&pointer, initial.clone());
                } else {
                    asset.remove(&pointer);
                }
            });
        }))
        .into_any_element()
}

fn render_remove_button(
    id: String,
    pointer: String,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    render_icon_button(
        &id,
        IconName::Close,
        "Remover",
        false,
        true,
        move |this: &mut VoxModStudioApp, _, cx| this.remove_audio_entry(&pointer, cx),
        cx,
    )
    .into_any_element()
}

fn render_audio_chips(
    asset: &AudioAsset,
    pointer: &'static str,
    empty_text: &'static str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let texts: Vec<String> = asset
        .texts(pointer)
        .into_iter()
        .map(str::to_string)
        .collect();
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(SPACE_1))
        .when(texts.is_empty(), |row| row.child(render_help(empty_text)))
        .children(texts.into_iter().map(|text| {
            div()
                .id(SharedString::from(format!("audio-chip-{pointer}-{text}")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(SPACE_1))
                .px(px(SPACE_2))
                .py(px(SPACE_1))
                .rounded(px(RADIUS_CONTROL))
                .border_1()
                .border_color(studio_border())
                .bg(studio_raised())
                .hover(|style| style.bg(studio_raised_hover()))
                .cursor_pointer()
                .text_xs()
                .text_color(studio_text())
                .child(text.clone())
                .child("×")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_selected_audio(cx, |asset| asset.remove_text(pointer, &text));
                }))
        }))
        .into_any_element()
}

fn option_position(options: &[(&str, &str)], key: &str) -> usize {
    options
        .iter()
        .position(|(option, _)| *option == key)
        .unwrap_or(0)
}
