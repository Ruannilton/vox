use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::ui::app_shell::{NumberFieldTarget, VoxModStudioApp};
use crate::ui::app_shell_vegetation::{
    RELATION_FIELDS, VegetationInput, VegetationNumber, VegetationSelect,
};
use crate::ui::controls::{
    render_error_text, render_icon_button, render_inspector_section, render_number_field,
    render_searchable_select, render_segmented,
};
use crate::ui::theme::{
    RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, studio_border, studio_raised, studio_raised_hover,
    studio_text,
};
use crate::ui::wfc_inspector::{render_help, render_labeled};
use crate::vegetation_model::{
    VEGETATION_RANGE_FIELDS, VegetationAsset, VegetationRelation, VegetationRelationTarget,
    VegetationTargetKind,
};

const TARGET_OPTIONS: [(&str, &str); 2] = [("block", "Bloco"), ("structure", "Estrutura")];
const TARGET_KINDS: [VegetationTargetKind; 2] =
    [VegetationTargetKind::Block, VegetationTargetKind::Structure];
const LAYER_OPTIONS: [(&str, &str); 4] = [
    ("surface", "Superfície"),
    ("cave_floor", "Chão de caverna"),
    ("cave_ceiling", "Teto"),
    ("cave_wall", "Parede"),
];
const RELATION_LABELS: [(&str, &str); 2] = [
    ("Fica longe de", "Escolha uma espécie ou #tag"),
    ("Só nasce perto de", "Escolha uma espécie ou #tag"),
];
const MAX_RELATION_RADIUS: u32 = 32;

pub(crate) fn render_vegetation_form(
    app: &VoxModStudioApp,
    species: &VegetationAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let mut form = div().flex().flex_col();
    if let Err(message) = species.fields() {
        return form
            .p(px(SPACE_3))
            .gap(px(SPACE_2))
            .child(render_error_text(&format!("O arquivo não pôde ser lido: {message}")))
            .child(render_help(format!(
                "Corrija {} em um editor de texto e recarregue o mod.",
                species.relative_path()
            )))
            .into_any_element();
    }
    if !app.vegetation_editor.problems.is_empty() {
        form = form.child(
            div().flex().flex_col().p(px(SPACE_3)).gap(px(SPACE_1)).children(
                app.vegetation_editor
                    .problems
                    .iter()
                    .map(|problem| render_error_text(problem)),
            ),
        );
    }
    form.child(render_target_section(app, species, cx))
        .child(render_place_section(app, species, cx))
        .child(render_distribution_section(app, species, cx))
        .child(render_neighbors_section(app, species, cx))
        .into_any_element()
}

fn render_target_section(
    app: &VoxModStudioApp,
    species: &VegetationAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let editor = &app.vegetation_editor;
    let kind = species.target().map_or(VegetationTargetKind::Block, |(kind, _)| kind);
    let content = form_column()
        .child(render_labeled("Nome", Input::new(editor.input(VegetationInput::Name))))
        .when_some(editor.name_error.as_deref(), |column, message| {
            column.child(render_error_text(message))
        })
        .child(render_segmented(
            "vegetation-target-kind",
            &TARGET_OPTIONS,
            TARGET_KINDS.iter().position(|&option| option == kind).unwrap_or(0),
            |this: &mut VoxModStudioApp, index, window, cx| {
                this.set_vegetation_target_kind(TARGET_KINDS[index], window, cx);
            },
            cx,
        ))
        .child(render_searchable_select(
            editor.select(VegetationSelect::Target),
            "Escolha o que nasce",
        ))
        .children(render_range(app, species, "height", cx))
        .child(render_labeled("Tags", render_chips(species, "tags", cx)))
        .child(Input::new(editor.input(VegetationInput::NewTag)))
        .child(render_help(
            "Outras espécies usam as tags em \"longe de\" e \"perto de\".",
        ));
    render_section("vegetation-target", "O que nasce", app, content, cx)
}

fn render_place_section(
    app: &VoxModStudioApp,
    species: &VegetationAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let editor = &app.vegetation_editor;
    let grows_underwater = species.grows_underwater();
    let is_block = matches!(species.target(), Some((VegetationTargetKind::Block, _)));
    let mut content = form_column()
        .child(render_segmented(
            "vegetation-layer",
            &LAYER_OPTIONS,
            LAYER_OPTIONS
                .iter()
                .position(|(key, _)| *key == species.layer())
                .unwrap_or(0),
            |this: &mut VoxModStudioApp, index, _, cx| {
                this.edit_selected_vegetation(cx, |species| {
                    species.set_layer(LAYER_OPTIONS[index].0);
                });
            },
            cx,
        ))
        .child(render_labeled("Biomas", render_chips(species, "biomes", cx)))
        .child(render_searchable_select(
            editor.select(VegetationSelect::NewBiome),
            "Adicionar bioma",
        ))
        .child(render_labeled("Solo", render_chips(species, "soil", cx)))
        .child(render_searchable_select(
            editor.select(VegetationSelect::NewSoil),
            "Adicionar bloco ou #tag",
        ))
        .child(
            Checkbox::new("vegetation-underwater")
                .label("Nasce debaixo d'água")
                .checked(grows_underwater)
                .on_click(cx.listener(|this, checked: &bool, window, cx| {
                    this.toggle_vegetation_underwater(*checked, window, cx);
                })),
        );
    if grows_underwater && is_block {
        content = content.child(
            Checkbox::new("vegetation-emerge")
                .label("Pode passar da superfície")
                .checked(species.emerges())
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    let can_emerge = *checked;
                    this.edit_selected_vegetation(cx, |species| species.set_emerges(can_emerge));
                })),
        );
    }
    for field in VEGETATION_RANGE_FIELDS.iter().filter(|field| field.key != "height") {
        content = content.children(render_range(app, species, field.key, cx));
    }
    render_section("vegetation-place", "Onde nasce", app, content, cx)
}

fn render_distribution_section(
    app: &VoxModStudioApp,
    species: &VegetationAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let has_group = species.group().is_some();
    let density = species.number("density").unwrap_or(0.1);
    let density_help = if density > 0.0 {
        format!("Tenta nascer em 1 de cada {:.0} colunas aceitas.", (1.0 / density).max(1.0))
    } else {
        "Com densidade 0 a espécie não nasce.".to_string()
    };
    let mut content = form_column()
        .child(render_number(app, VegetationNumber::Density, "Densidade", cx))
        .child(render_help(density_help))
        .child(render_number(app, VegetationNumber::Spacing, "Distância mínima entre iguais", cx))
        .child(
            Checkbox::new("vegetation-group")
                .label("Nasce em grupos")
                .checked(has_group)
                .on_click(cx.listener(|this, checked: &bool, window, cx| {
                    this.toggle_vegetation_group(*checked, window, cx);
                })),
        );
    if has_group {
        content = content
            .child(render_number(app, VegetationNumber::GroupRadius, "Raio do grupo", cx))
            .child(render_number(app, VegetationNumber::GroupDistance, "Distância entre grupos", cx))
            .child(render_number(app, VegetationNumber::GroupOutside, "Fora dos grupos", cx))
            .child(render_help(
                "Fora dos grupos: 0 não nasce nenhuma; 1 nasce como dentro.",
            ));
    }
    render_section("vegetation-distribution", "Distribuição", app, content, cx)
}

fn render_neighbors_section(
    app: &VoxModStudioApp,
    species: &VegetationAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let mut content = form_column()
        .child(render_number(app, VegetationNumber::Priority, "Prioridade", cx))
        .child(render_help(
            "Quando duas espécies disputam o lugar, vence a de maior prioridade.",
        ));
    for (field_index, (title, placeholder)) in RELATION_LABELS.into_iter().enumerate() {
        content = content.child(render_labeled(
            title,
            form_column()
                .children(
                    species
                        .relations(RELATION_FIELDS[field_index])
                        .iter()
                        .enumerate()
                        .map(|(index, relation)| render_relation(field_index, index, relation, cx)),
                )
                .child(render_searchable_select(
                    app.vegetation_editor.select(VegetationSelect::NewRelation(field_index)),
                    placeholder,
                )),
        ));
    }
    content = content.child(render_help(
        "\"Perto de\" só enxerga espécies com prioridade maior que a desta.",
    ));
    render_section("vegetation-neighbors", "Convivência", app, content, cx)
}

fn render_relation(
    field_index: usize,
    index: usize,
    relation: &VegetationRelation,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let key = RELATION_FIELDS[field_index];
    let label = match &relation.target {
        VegetationRelationTarget::Species(name) => name.clone(),
        VegetationRelationTarget::Tag(tag) => format!("#{tag}"),
    };
    let radius = relation.radius;
    let radius_button = |id: &str, icon: IconName, tooltip: &str, wanted: u32| {
        (format!("{id}-{key}-{index}"), icon, tooltip.to_string(), wanted.clamp(1, MAX_RELATION_RADIUS))
    };
    let [smaller, larger] = [
        radius_button("vegetation-smaller", IconName::Minus, "Diminuir raio", radius.saturating_sub(1)),
        radius_button("vegetation-larger", IconName::Plus, "Aumentar raio", radius + 1),
    ]
    .map(|(id, icon, tooltip, wanted)| {
        render_icon_button(
            &id,
            icon,
            &tooltip,
            false,
            true,
            move |this: &mut VoxModStudioApp, _, cx| {
                this.edit_vegetation_relations(key, cx, |relations| {
                    if let Some(relation) = relations.get_mut(index) {
                        relation.radius = wanted;
                    }
                });
            },
            cx,
        )
        .into_any_element()
    });
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_1))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(studio_text())
                .child(label),
        )
        .child(smaller)
        .child(
            div()
                .w(px(64.0))
                .text_center()
                .text_xs()
                .text_color(studio_text())
                .font_family(cx.theme().mono_font_family.clone())
                .child(format!("{radius} blocos")),
        )
        .child(larger)
        .child(render_icon_button(
            &format!("vegetation-remove-{key}-{index}"),
            IconName::Close,
            "Remover",
            false,
            true,
            move |this: &mut VoxModStudioApp, _, cx| {
                this.edit_vegetation_relations(key, cx, |relations| {
                    if index < relations.len() {
                        relations.remove(index);
                    }
                });
            },
            cx,
        ))
        .into_any_element()
}

fn render_range(
    app: &VoxModStudioApp,
    species: &VegetationAsset,
    key: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> Option<AnyElement> {
    let (index, field) = VEGETATION_RANGE_FIELDS
        .iter()
        .enumerate()
        .find(|(_, field)| field.key == key)?;
    if !species.accepts_range(field) {
        return None;
    }
    let mono = cx.theme().mono_font_family.clone();
    let side = |side: usize| {
        div()
            .flex_1()
            .min_w_0()
            .font_family(mono.clone())
            .child(Input::new(
                app.vegetation_editor.input(VegetationInput::RangeSide(index, side)),
            ))
    };
    let element = render_labeled(
        &format!("{} ({})", field.label, field.unit),
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(SPACE_2))
            .child(side(0))
            .child(render_help("até"))
            .child(side(1)),
    )
    .into_any_element();
    Some(element)
}

fn render_number(
    app: &VoxModStudioApp,
    number: VegetationNumber,
    label: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let target = NumberFieldTarget::Vegetation(number);
    render_number_field(
        &format!("vegetation-{number:?}"),
        label,
        app.vegetation_editor.number(number),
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
    species: &VegetationAsset,
    key: &'static str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let texts: Vec<String> = species.texts(key).into_iter().map(str::to_string).collect();
    let is_empty = texts.is_empty();
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(SPACE_1))
        .when(is_empty, |row| {
            row.child(render_help(if key == "tags" { "Nenhuma" } else { "Qualquer um" }))
        })
        .children(texts.into_iter().map(|text| {
            let label = text.clone();
            div()
                .id(SharedString::from(format!("vegetation-chip-{key}-{text}")))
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
                .child(label)
                .child("×")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.remove_vegetation_text(key, &text, cx);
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
