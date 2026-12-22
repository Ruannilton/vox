use gpui_kit::component::button::Button;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::ecs_model::{EventFilterKind, find_native_event};
use crate::ui::app_shell::VoxModStudioApp;
use crate::ui::controls::{render_inspector_section, render_searchable_select};
use crate::ui::theme::{
    RADIUS_CONTROL, SPACE_1, SPACE_2, studio_accent, studio_control_border, studio_danger,
    studio_muted, studio_raised, studio_text,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventBindingTarget {
    Block(usize),
    StaticStructure(usize),
    ProceduralStructure(usize),
    Mob(String),
}

struct MatchedEventBinding {
    system_id: String,
    event_label: String,
    via_tag: Option<String>,
}

pub fn render_event_bindings_section(
    app: &mut VoxModStudioApp,
    target: EventBindingTarget,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let section_id: &'static str = match target {
        EventBindingTarget::Block(_) => "ecs-events-block",
        EventBindingTarget::StaticStructure(_) | EventBindingTarget::ProceduralStructure(_) => {
            "ecs-events-structure"
        }
        EventBindingTarget::Mob(_) => "ecs-events-mob",
    };
    let section_key = section_id.to_string();
    let collapsed = app.is_section_collapsed(section_id);
    let mod_id = app.project.manifest.id.clone();

    let Some((raw_name, qualified_name, filter_kind, block_tags)) =
        resolve_binding_target(&app.project, &mod_id, &target)
    else {
        return render_inspector_section(
            section_id,
            "Eventos & Reações",
            collapsed,
            move |this, _, cx| this.toggle_section(&section_key, cx),
            div()
                .text_xs()
                .text_color(studio_muted())
                .child("Nenhum alvo selecionado."),
            cx,
        )
        .into_any_element();
    };

    let mut bindings: Vec<MatchedEventBinding> = Vec::new();
    for system in &app.project.ecs_systems {
        let Some(event_id) = system.message_read.as_deref().filter(|s| !s.is_empty()) else {
            continue;
        };
        let event_label = find_native_event(event_id)
            .map(|schema| schema.display_name.to_string())
            .unwrap_or_else(|| event_id.to_string());
        for filter in &system.event_filters {
            if filter.kind == filter_kind
                && filter.values.iter().any(|value| value == &qualified_name)
            {
                bindings.push(MatchedEventBinding {
                    system_id: system.id.clone(),
                    event_label: event_label.clone(),
                    via_tag: None,
                });
            }
            if filter_kind == EventFilterKind::Block && filter.kind == EventFilterKind::BlockTag {
                for tag in &block_tags {
                    if filter.values.iter().any(|value| value == tag) {
                        bindings.push(MatchedEventBinding {
                            system_id: system.id.clone(),
                            event_label: event_label.clone(),
                            via_tag: Some(tag.clone()),
                        });
                    }
                }
            }
        }
    }

    let mono = cx.theme().mono_font_family.clone();
    let can_create_reactive =
        matches!(filter_kind, EventFilterKind::Block | EventFilterKind::Structure);
    let bind_qualified = qualified_name.clone();
    let create_raw = raw_name;
    let create_qualified = qualified_name.clone();

    render_inspector_section(
        section_id,
        "Eventos & Reações",
        collapsed,
        move |this: &mut VoxModStudioApp, _, cx| this.toggle_section(&section_key, cx),
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .when(bindings.is_empty(), |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child("Nenhum sistema reativo vinculado."),
                )
            })
            .children(bindings.into_iter().enumerate().map(|(row_idx, binding)| {
                let open_id = binding.system_id.clone();
                let unbind_id = binding.system_id.clone();
                let unbind_qualified = qualified_name.clone();
                let is_direct = binding.via_tag.is_none();
                div()
                    .flex()
                    .flex_col()
                    .p(px(SPACE_2))
                    .gap(px(SPACE_1))
                    .rounded(px(RADIUS_CONTROL))
                    .bg(studio_raised())
                    .border_1()
                    .border_color(studio_control_border())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(SPACE_1))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(studio_text())
                                    .child(binding.event_label),
                            )
                            .when_some(binding.via_tag, |el, tag| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(studio_accent())
                                        .child(format!("via tag #{tag}")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(SPACE_1))
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_xs()
                                    .text_color(studio_muted())
                                    .child(binding.system_id),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(SPACE_1))
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "{section_id}-open-{row_idx}"
                                        )))
                                        .label("Abrir")
                                        .h(px(22.0))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_ecs_system_by_id(&open_id, window, cx);
                                        })),
                                    )
                                    .when(is_direct, |el| {
                                        el.child(
                                            Button::new(SharedString::from(format!(
                                                "{section_id}-rm-{row_idx}"
                                            )))
                                            .label("×")
                                            .h(px(22.0))
                                            .text_color(studio_danger())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.unbind_asset_from_ecs_system(
                                                    &unbind_id,
                                                    filter_kind,
                                                    &unbind_qualified,
                                                    cx,
                                                );
                                            })),
                                        )
                                    }),
                            ),
                    )
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(SPACE_1))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(render_searchable_select(
                                &app.event_bind_system_select,
                                "Vincular a sistema…",
                            )),
                    )
                    .child(
                        Button::new(SharedString::from(format!("{section_id}-bind-btn")))
                            .label("+ Vincular")
                            .h(px(28.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(system_id) = this
                                    .event_bind_system_select
                                    .read(cx)
                                    .selected_value()
                                    .cloned()
                                {
                                    this.bind_asset_to_ecs_system(
                                        &system_id,
                                        filter_kind,
                                        &bind_qualified,
                                        cx,
                                    );
                                }
                            })),
                    ),
            )
            .when(can_create_reactive, |el| {
                el.child(
                    Button::new(SharedString::from(format!("{section_id}-new-reactive")))
                        .label("+ Novo sistema reativo")
                        .h(px(28.0))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.create_reactive_system_for_asset(
                                filter_kind,
                                &create_raw,
                                &create_qualified,
                                window,
                                cx,
                            );
                        })),
                )
            }),
        cx,
    )
    .into_any_element()
}

fn resolve_binding_target(
    project: &crate::model::ModProject,
    mod_id: &str,
    target: &EventBindingTarget,
) -> Option<(String, String, EventFilterKind, Vec<String>)> {
    match target {
        EventBindingTarget::Block(idx) => {
            let block = project.blocks.get(*idx)?;
            let qualified = qualify_id(mod_id, &block.name);
            Some((
                block.name.clone(),
                qualified,
                EventFilterKind::Block,
                block.tags.clone(),
            ))
        }
        EventBindingTarget::StaticStructure(idx) => {
            let structure = project.static_structures.get(*idx)?;
            let qualified = qualify_id(mod_id, &structure.name);
            Some((
                structure.name.clone(),
                qualified,
                EventFilterKind::Structure,
                Vec::new(),
            ))
        }
        EventBindingTarget::ProceduralStructure(idx) => {
            let structure = project.procedural_structures.get(*idx)?;
            let qualified = qualify_id(mod_id, &structure.name);
            Some((
                structure.name.clone(),
                qualified,
                EventFilterKind::Structure,
                Vec::new(),
            ))
        }
        EventBindingTarget::Mob(name) => Some((
            name.clone(),
            qualify_id(mod_id, name),
            EventFilterKind::MobSpecies,
            Vec::new(),
        )),
    }
}

fn qualify_id(mod_id: &str, raw: &str) -> String {
    if raw.contains(':') {
        raw.to_string()
    } else {
        format!("{mod_id}:{raw}")
    }
}
