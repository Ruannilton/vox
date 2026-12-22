use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::model::{ComponentFieldKind, parse_mob_custom_components};
use crate::ui::app_shell::VoxModStudioApp;
use crate::ui::controls::{render_inspector_section, render_searchable_select};
use crate::ui::theme::{
    RADIUS_CONTROL, SPACE_1, SPACE_2, studio_border, studio_control_border, studio_danger,
    studio_field, studio_muted, studio_ok, studio_raised, studio_swatch_border, studio_text,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachmentTarget {
    Block(usize),
    StaticStructure(usize),
    ProceduralStructure(usize),
    Mob(String),
}

impl AttachmentTarget {
    pub fn target_tag(&self) -> &'static str {
        match self {
            Self::Block(_) => "block",
            Self::StaticStructure(_) | Self::ProceduralStructure(_) => "structure",
            Self::Mob(_) => "mob",
        }
    }

    pub fn cache_prefix(&self) -> String {
        match self {
            Self::Block(idx) => format!("block:{idx}"),
            Self::StaticStructure(idx) => format!("sstruct:{idx}"),
            Self::ProceduralStructure(idx) => format!("pstruct:{idx}"),
            Self::Mob(name) => format!("mob:{name}"),
        }
    }
}

pub fn render_component_attachments_section(
    app: &mut VoxModStudioApp,
    target: AttachmentTarget,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let section_id: &'static str = match target {
        AttachmentTarget::Block(_) => "ecs-attach-block",
        AttachmentTarget::StaticStructure(_) | AttachmentTarget::ProceduralStructure(_) => {
            "ecs-attach-structure"
        }
        AttachmentTarget::Mob(_) => "ecs-attach-mob",
    };
    let section_key = section_id.to_string();
    let collapsed = app.is_section_collapsed(section_id);
    let components = read_target_components(&app.project, &target);
    let dense_warning = match &target {
        AttachmentTarget::Block(idx) => app
            .project
            .blocks
            .get(*idx)
            .is_some_and(|b| !components.is_empty() && app.project.is_dense_terrain_block(&b.name)),
        _ => false,
    };
    let catalog = app.project.all_component_catalog();
    let mono = cx.theme().mono_font_family.clone();
    let attach_target = target.clone();
    let prefix = target.cache_prefix();
    let section_key_toggle = section_key;

    render_inspector_section(
        section_id,
        "Componentes ECS",
        collapsed,
        move |this, _, cx| this.toggle_section(&section_key_toggle, cx),
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .when(!components.is_empty(), |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(studio_ok())
                        .child("Entidade ECS ativa"),
                )
            })
            .when(dense_warning, |el| {
                el.child(
                    div()
                        .p(px(SPACE_2))
                        .rounded(px(RADIUS_CONTROL))
                        .bg(studio_field())
                        .border_1()
                        .border_color(studio_danger())
                        .text_xs()
                        .text_color(studio_danger())
                        .child("Atenção: bloco usado em terreno de bioma — entidades ECS em blocos densos impactam performance."),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(SPACE_2))
                    .child(
                        div().flex_1().min_w_0().child(render_searchable_select(
                            &app.component_attach_select,
                            "Selecionar componente…",
                        )),
                    )
                    .child(
                        Button::new("ecs-attach-add-btn")
                            .label("+ Adicionar")
                            .h(px(28.0))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(comp_id) = this
                                    .component_attach_select
                                    .read(cx)
                                    .selected_value()
                                    .cloned()
                                {
                                    this.attach_component_to_target(
                                        attach_target.clone(),
                                        &comp_id,
                                        window,
                                        cx,
                                    );
                                }
                            })),
                    ),
            )
            .when(components.is_empty(), |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(studio_muted())
                        .child("Nenhum componente ECS anexado."),
                )
            })
            .children(components.into_iter().map(|(comp_id, comp_value)| {
                let schema = catalog.iter().find(|c| c.id == comp_id).cloned();
                let title = schema
                    .as_ref()
                    .map(|s| {
                        if s.display_name.is_empty() {
                            s.id.clone()
                        } else {
                            s.display_name.clone()
                        }
                    })
                    .unwrap_or_else(|| comp_id.clone());
                let reset_target = target.clone();
                let reset_id = comp_id.clone();
                let remove_target = target.clone();
                let remove_id = comp_id.clone();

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
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(studio_text())
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .text_color(studio_muted())
                                            .child(comp_id.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(SPACE_1))
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "ecs-att-rst-{comp_id}"
                                        )))
                                        .label("Padrão")
                                        .h(px(24.0))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.reset_component_to_defaults(
                                                reset_target.clone(),
                                                &reset_id,
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "ecs-att-rm-{comp_id}"
                                        )))
                                        .label("Remover")
                                        .h(px(24.0))
                                        .text_color(studio_danger())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.remove_component_from_target(
                                                remove_target.clone(),
                                                &remove_id,
                                                window,
                                                cx,
                                            );
                                        })),
                                    ),
                            ),
                    )
                    .when_some(schema.as_ref(), |card, sch| {
                        card.when(sch.is_tag || sch.fields.is_empty(), |c| {
                            c.child(
                                div()
                                    .text_xs()
                                    .text_color(studio_muted())
                                    .child("Tag (sem propriedades)"),
                            )
                        })
                        .children(sch.fields.iter().map(|field| {
                            let val = comp_value
                                .get(&field.name)
                                .cloned()
                                .unwrap_or_else(|| field.default.clone());
                            let input_key = format!("{prefix}::{comp_id}::{}", field.name);
                            let input_ent = app.attachment_field_inputs.get(&input_key).cloned();
                            match field.kind {
                                ComponentFieldKind::Bool => {
                                    let checked = val.as_bool().unwrap_or_else(|| {
                                        val.as_u64().is_some_and(|n| n != 0)
                                    });
                                    let t = target.clone();
                                    let cid = comp_id.clone();
                                    let fname = field.name.clone();
                                    div()
                                        .pt(px(SPACE_1))
                                        .child(
                                            Checkbox::new(SharedString::from(format!(
                                                "ecs-bool-{prefix}-{comp_id}-{}",
                                                field.name
                                            )))
                                            .label(field.name.clone())
                                            .checked(checked)
                                            .on_click(cx.listener(
                                                move |this, state: &bool, _, cx| {
                                                    this.update_attachment_field_value(
                                                        t.clone(),
                                                        &cid,
                                                        &fname,
                                                        json!(*state),
                                                        cx,
                                                    );
                                                },
                                            )),
                                        )
                                        .into_any_element()
                                }
                                ComponentFieldKind::ColorRgb => {
                                    let swatch = parse_rgb_swatch(&val);
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(SPACE_1))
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
                                                        .child(field.name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .w(px(28.0))
                                                        .h(px(20.0))
                                                        .rounded(px(2.0))
                                                        .border_1()
                                                        .border_color(studio_swatch_border())
                                                        .bg(swatch),
                                                ),
                                        )
                                        .when_some(input_ent, |el, ent| el.child(Input::new(&ent)))
                                        .into_any_element()
                                }
                                _ => div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(SPACE_1))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(studio_muted())
                                                    .child(field.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(studio_muted())
                                                    .child(field.kind.display_label()),
                                            ),
                                    )
                                    .when_some(input_ent, |el, ent| el.child(Input::new(&ent)))
                                    .into_any_element(),
                            }
                        }))
                    })
                    .when(schema.is_none(), |card| {
                        card.child(
                            div()
                                .text_xs()
                                .text_color(studio_border())
                                .child("Schema não encontrado no catálogo"),
                        )
                    })
            })),
        cx,
    )
}

fn read_target_components(
    project: &crate::model::ModProject,
    target: &AttachmentTarget,
) -> std::collections::BTreeMap<String, Value> {
    match target {
        AttachmentTarget::Block(idx) => project
            .blocks
            .get(*idx)
            .map(|b| b.custom_components.clone())
            .unwrap_or_default(),
        AttachmentTarget::StaticStructure(idx) => project
            .static_structures
            .get(*idx)
            .map(|s| s.custom_components.clone())
            .unwrap_or_default(),
        AttachmentTarget::ProceduralStructure(idx) => project
            .procedural_structures
            .get(*idx)
            .map(|s| s.custom_components.clone())
            .unwrap_or_default(),
        AttachmentTarget::Mob(name) => project
            .mob_definitions
            .get(name)
            .map(|raw| parse_mob_custom_components(raw))
            .unwrap_or_default(),
    }
}

fn parse_rgb_swatch(value: &Value) -> Hsla {
    if let Some(arr) = value.as_array()
        && arr.len() >= 3
    {
        let r = arr[0].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32;
        let g = arr[1].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32;
        let b = arr[2].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32;
        return Rgba { r, g, b, a: 1.0 }.into();
    }
    Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    }
    .into()
}
