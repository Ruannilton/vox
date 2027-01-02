use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use vox_vpack::texture_animation::{TextureAnimation, TextureAnimationMode};

use crate::model::BlockAsset;
use crate::ui::app_shell::{NumberFieldTarget, VoxModStudioApp};
use crate::ui::app_shell_texture_animation::TextureAnimationNumber;
use crate::ui::controls::{
    render_error_text, render_inspector_section, render_number_field, render_segmented,
};
use crate::ui::theme::SPACE_2;
use crate::ui::wfc_inspector::render_help;

const SECTION: &str = "block-texture-animation";
const NUMBER_FIELDS: [(TextureAnimationNumber, &str); 4] = [
    (TextureAnimationNumber::Columns, "Colunas"),
    (TextureAnimationNumber::Rows, "Linhas"),
    (TextureAnimationNumber::Frames, "Quadros"),
    (TextureAnimationNumber::FrameMilliseconds, "Tempo por quadro (ms)"),
];

pub(crate) fn render_texture_animation_section(
    app: &VoxModStudioApp,
    block: &BlockAsset,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let is_collapsed = app.is_section_collapsed(SECTION);
    let animation = app
        .selected_texture_reference()
        .and_then(|reference| reference.animation.clone());
    let has_texture = app
        .selected_texture_reference()
        .is_some_and(|reference| !reference.name.is_empty());
    let fields = animation.map(|animation| render_fields(app, &animation, cx));
    let help = if block.texture.slots().len() > 1 {
        "Vale para a face escolhida no painel Texturas."
    } else {
        "Vale para todas as faces do bloco."
    };
    render_inspector_section(
        SECTION,
        "Textura animada",
        is_collapsed,
        |this, _, cx| this.toggle_section(SECTION, cx),
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .child(render_help(help))
            .when(!has_texture, |column| {
                column.child(render_help("Escolha uma textura antes de animar."))
            })
            .when(has_texture, |column| {
                column.child(
                    Checkbox::new("blk-texture-animated")
                        .label("A textura é uma folha de quadros")
                        .checked(fields.is_some())
                        .on_click(cx.listener(|this, checked: &bool, window, cx| {
                            this.toggle_texture_animation(*checked, window, cx);
                        })),
                )
            })
            .children(fields),
        cx,
    )
    .into_any_element()
}

fn render_fields(
    app: &VoxModStudioApp,
    animation: &TextureAnimation,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let problem = app
        .selected_texture_reference()
        .and_then(|reference| app.project.find_texture(&reference.name))
        .and_then(|sheet| animation.layout(sheet.width, sheet.height).err());
    let numbers: Vec<AnyElement> = NUMBER_FIELDS
        .into_iter()
        .map(|(number, label)| render_number(app, number, label, cx))
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(px(SPACE_2))
        .children(numbers)
        .when_some(problem, |column, problem| {
            column.child(render_error_text(&format!("Erro: {problem}")))
        })
        .child(render_segmented(
            "blk-texture-animation-mode",
            &[("loop", "Repetir"), ("ping-pong", "Ir e voltar")],
            usize::from(animation.mode == TextureAnimationMode::PingPong),
            |this, index, _, cx| {
                this.edit_texture_animation(cx, |animation| {
                    animation.mode = if index == 0 {
                        TextureAnimationMode::Loop
                    } else {
                        TextureAnimationMode::PingPong
                    };
                });
            },
            cx,
        ))
        .child(
            Checkbox::new("blk-texture-animation-blend")
                .label("Suavizar a troca de quadros")
                .checked(animation.blend)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    let is_blended = *checked;
                    this.edit_texture_animation(cx, |animation| animation.blend = is_blended);
                })),
        )
        .into_any_element()
}

fn render_number(
    app: &VoxModStudioApp,
    number: TextureAnimationNumber,
    label: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let target = NumberFieldTarget::TextureAnimation(number);
    render_number_field(
        &format!("texture-animation-{number:?}"),
        label,
        app.texture_animation_editor.number(number),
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
