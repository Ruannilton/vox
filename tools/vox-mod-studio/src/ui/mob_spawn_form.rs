use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::mob_spawn_model::{
    MobSpawnDocument, MobSpawnRuleFields, SPAWN_LAYERS, SPAWN_RANGE_FIELDS, format_day_time,
    read_spawn_document, spawn_problems,
};
use crate::ui::app_shell::{NumberFieldTarget, VoxModStudioApp};
use crate::ui::app_shell_mob_spawn::{MobSpawnInput, MobSpawnList, MobSpawnNumber};
use crate::ui::controls::{
    render_error_text, render_icon_button, render_inspector_section, render_number_field,
    render_searchable_select, render_segmented,
};
use crate::ui::theme::{
    RADIUS_CONTROL, SPACE_1, SPACE_2, studio_accent, studio_border, studio_raised,
    studio_raised_hover, studio_selection_bg, studio_text,
};
use crate::ui::wfc_inspector::{render_help, render_labeled};

const ROW_HEIGHT: f32 = 28.0;

pub(crate) fn render_mob_spawn_form(
    app: &VoxModStudioApp,
    mob_name: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let Some(mob_json) = app.project.mob_definitions.get(mob_name) else {
        return div().into_any_element();
    };
    let document = match read_spawn_document(mob_json) {
        Ok(document) => document,
        Err(message) => {
            let content = form_column()
                .child(render_error_text(&format!("Erro: {message}")))
                .child(render_help(format!(
                    "Corrija mobs/{mob_name}.json em um editor de texto e recarregue o mod."
                )));
            return render_section("mob-spawn-rules", "Nascimento", app, content, cx);
        }
    };
    let problems = spawn_problems(&app.project, mob_name, mob_json);
    let mut form = div()
        .flex()
        .flex_col()
        .child(render_rules_section(app, &document, &problems, cx));
    if let Some(rule) = document.rules.get(app.mob_spawn_editor.selected_rule) {
        form = form
            .child(render_place_section(app, rule, document.default_layer, cx))
            .child(render_moment_section(app, rule, cx))
            .child(render_quantity_section(app, cx));
    }
    form.into_any_element()
}

fn render_rules_section(
    app: &VoxModStudioApp,
    document: &MobSpawnDocument,
    problems: &[String],
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let selected_rule = app.mob_spawn_editor.selected_rule;
    let mut content = form_column();
    for problem in problems {
        content = content.child(render_error_text(&format!("Erro: {problem}")));
    }
    if document.rules.is_empty() {
        content = content.child(render_help(
            "Sem regras, este mob não nasce sozinho no mundo. Um sistema ECS ainda pode criá-lo.",
        ));
    }
    for (index, rule) in document.rules.iter().enumerate() {
        content = content.child(render_rule_row(
            index,
            &rule.summary(document.default_layer),
            index == selected_rule,
            cx,
        ));
    }
    let content = content.child(
        Button::new("mob-spawn-add-rule")
            .label("Adicionar regra")
            .h(px(ROW_HEIGHT))
            .on_click(cx.listener(|this, _, window, cx| this.add_spawn_rule(window, cx))),
    );
    render_section("mob-spawn-rules", "Nascimento", app, content, cx)
}

fn render_rule_row(
    index: usize,
    summary: &str,
    is_selected: bool,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let label = div()
        .id(SharedString::from(format!("mob-spawn-rule-{index}")))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h(px(ROW_HEIGHT))
        .px(px(SPACE_2))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .cursor_pointer()
        .text_sm()
        .text_color(studio_text())
        .when(is_selected, |row| {
            row.bg(studio_selection_bg()).border_color(studio_accent())
        })
        .when(!is_selected, |row| {
            row.bg(studio_raised())
                .border_color(studio_border())
                .hover(|style| style.bg(studio_raised_hover()))
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            this.select_spawn_rule(index, window, cx);
        }))
        .child(div().min_w_0().truncate().child(format!("{}. {summary}", index + 1)));
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_1))
        .child(label)
        .child(render_icon_button(
            &format!("mob-spawn-remove-rule-{index}"),
            IconName::Close,
            "Remover regra",
            false,
            true,
            move |this: &mut VoxModStudioApp, window, cx| {
                this.remove_spawn_rule(index, window, cx);
            },
            cx,
        ))
        .into_any_element()
}

fn render_place_section(
    app: &VoxModStudioApp,
    rule: &MobSpawnRuleFields,
    default_layer: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let editor = &app.mob_spawn_editor;
    let layer = rule.layer(default_layer);
    let mut content = form_column().child(render_segmented(
        "mob-spawn-layer",
        &SPAWN_LAYERS,
        SPAWN_LAYERS.iter().position(|(key, _)| *key == layer).unwrap_or(0),
        |this: &mut VoxModStudioApp, index, _, cx| {
            this.edit_selected_spawn_rule(cx, |rule| rule.set_layer(SPAWN_LAYERS[index].0));
        },
        cx,
    ));
    for (list, title, placeholder) in [
        (MobSpawnList::Biomes, "Biomas", "Adicionar bioma"),
        (MobSpawnList::Soil, "Chão", "Adicionar bloco ou #tag"),
    ] {
        content = content
            .child(render_labeled(title, render_chips(rule, list, cx)))
            .child(render_searchable_select(editor.select(list), placeholder))
            .child(Input::new(editor.input(MobSpawnInput::ExternalName(list))));
    }
    for (index, field) in SPAWN_RANGE_FIELDS.iter().enumerate() {
        content = content.child(render_range(app, index, field.label, cx));
    }
    render_section("mob-spawn-place", "Onde nasce", app, content, cx)
}

fn render_moment_section(
    app: &VoxModStudioApp,
    rule: &MobSpawnRuleFields,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let is_limited = rule.has_time_of_day();
    let mut content = form_column().child(
        Checkbox::new("mob-spawn-time")
            .label("Só em parte do dia")
            .checked(is_limited)
            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                this.toggle_spawn_time_of_day(*checked, window, cx);
            })),
    );
    if is_limited {
        content = content
            .child(render_number(app, MobSpawnNumber::TimeFrom, "Início", cx))
            .child(render_number(app, MobSpawnNumber::TimeTo, "Fim", cx));
        if let Some([from, to]) = rule.time_of_day() {
            content = content.child(render_help(format!(
                "Nasce das {} às {}. 0 é meia-noite e 0,5 é meio-dia.",
                format_day_time(from),
                format_day_time(to)
            )));
        }
    }
    render_section("mob-spawn-moment", "Quando nasce", app, content, cx)
}

fn render_quantity_section(
    app: &VoxModStudioApp,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let content = form_column()
        .child(render_number(app, MobSpawnNumber::GroupMinimum, "Grupo: mínimo", cx))
        .child(render_number(app, MobSpawnNumber::GroupMaximum, "Grupo: máximo", cx))
        .child(render_number(app, MobSpawnNumber::Weight, "Peso", cx))
        .child(render_help(
            "Entre as regras que servem no lugar, a de maior peso é sorteada mais vezes.",
        ))
        .child(render_number(app, MobSpawnNumber::MaxPerArea, "Máximo na área", cx))
        .child(render_number(app, MobSpawnNumber::AreaRadius, "Raio da área (blocos)", cx))
        .child(render_help(
            "Não nasce mais nenhum quando já há esse número da espécie dentro do raio.",
        ));
    render_section("mob-spawn-quantity", "Quantos nascem", app, content, cx)
}

fn render_range(
    app: &VoxModStudioApp,
    index: usize,
    label: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let side = |side: usize| {
        div()
            .flex_1()
            .min_w_0()
            .font_family(mono.clone())
            .child(Input::new(
                app.mob_spawn_editor.input(MobSpawnInput::RangeSide(index, side)),
            ))
    };
    render_labeled(
        label,
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(SPACE_2))
            .child(side(0))
            .child(render_help("até"))
            .child(side(1)),
    )
    .into_any_element()
}

fn render_number(
    app: &VoxModStudioApp,
    number: MobSpawnNumber,
    label: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let target = NumberFieldTarget::MobSpawn(number);
    render_number_field(
        &format!("mob-spawn-{number:?}"),
        label,
        app.mob_spawn_editor.number(number),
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

fn render_chips(
    rule: &MobSpawnRuleFields,
    list: MobSpawnList,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let key = list.key();
    let texts: Vec<String> = rule.texts(key).into_iter().map(str::to_string).collect();
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(SPACE_1))
        .when(texts.is_empty(), |row| row.child(render_help("Qualquer um")))
        .children(texts.into_iter().map(|text| {
            div()
                .id(SharedString::from(format!("mob-spawn-chip-{key}-{text}")))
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
                    this.edit_selected_spawn_rule(cx, |rule| rule.remove_text(key, &text));
                }))
        }))
        .into_any_element()
}

fn render_section(
    id: &'static str,
    title: &str,
    app: &VoxModStudioApp,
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

fn form_column() -> Div {
    div().flex().flex_col().gap(px(SPACE_2))
}
