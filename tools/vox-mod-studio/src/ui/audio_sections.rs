use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use vox_vpack::bbmodel::MobAnimAudioMarker;

use crate::audio_fields::{
    AudioNumberScope, BLOCK_AUDIO_EVENTS, MOB_AUDIO_EVENTS, audio_event_label,
};
use crate::audio_model::{
    AudioBinding, BindingOrigin, bound_event, bound_material, trigger_boxes, zones_of_biome,
    zones_of_structure,
};
use crate::model::strip_mod_prefix;
use crate::ui::app_shell::VoxModStudioApp;
use crate::ui::app_shell_audio::AudioChoiceTarget;
use crate::ui::audio_form::{
    form_column, render_audio_numbers, render_audio_section, render_choice_button,
    render_selectable_row,
};
use crate::ui::controls::render_icon_button;
use crate::ui::theme::{
    CONTROL_HEIGHT, SPACE_1, SPACE_2, studio_accent, studio_field, studio_text,
};
use crate::ui::wfc_inspector::{render_help, render_labeled};

const TIMELINE_HEIGHT: f32 = 12.0;
const MARKER_WIDTH: f32 = 2.0;
const SELECTED_MARKER_WIDTH: f32 = 5.0;

pub(crate) fn render_block_audio_section(
    app: &VoxModStudioApp,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let mut content = form_column();
    if let Some(block) = app.project.blocks.get(app.selected_block_index) {
        content = content.child(render_binding_row(
            app,
            "Material acústico",
            bound_material(&app.project, &block.name, &block.tags),
            AudioChoiceTarget::BlockMaterial,
            cx,
        ));
        for kind in BLOCK_AUDIO_EVENTS {
            content = content.child(render_binding_row(
                app,
                audio_event_label(kind),
                bound_event(&app.project, kind, &block.name, &block.tags),
                AudioChoiceTarget::BlockEvent(kind),
                cx,
            ));
        }
    }
    content = content.child(render_help(
        "O som do vento na folhagem só toca em blocos que deixam o vento passar, como folhas.",
    ));
    render_audio_section(app, "block-audio", "Áudio", content, cx)
}

pub(crate) fn render_mob_audio_sections(
    app: &VoxModStudioApp,
    mob: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let mut content = form_column();
    for kind in MOB_AUDIO_EVENTS {
        content = content.child(render_binding_row(
            app,
            audio_event_label(kind),
            bound_event(&app.project, kind, mob, &[]),
            AudioChoiceTarget::MobEvent(kind),
            cx,
        ));
    }
    div()
        .flex()
        .flex_col()
        .child(render_audio_section(app, "mob-audio", "Áudio", content, cx))
        .child(render_marker_section(app, mob, cx))
        .into_any_element()
}

pub(crate) fn render_biome_audio_section(
    app: &VoxModStudioApp,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let zones = app
        .project
        .biomes
        .get(app.selected_biome_index)
        .map(|biome| zones_of_biome(&app.project, &biome.name))
        .unwrap_or_default();
    let content = form_column()
        .when(zones.is_empty(), |column| {
            column.child(render_help("Este bioma usa só os sons gerais de ambiente."))
        })
        .children(render_zone_rows(app, zones, cx))
        .child(render_choice_button(
            "biome-audio-zone",
            "Adicionar zona de som",
            AudioChoiceTarget::BiomeZone,
            cx,
        ))
        .child(render_help(
            "Uma zona guarda o som ambiente, o vento, os sons soltos e o som de entrada.",
        ));
    render_audio_section(app, "biome-audio", "Áudio", content, cx)
}

pub(crate) fn render_structure_audio_section(
    app: &VoxModStudioApp,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let zones = app
        .selected_structure_name()
        .map(|structure| zones_of_structure(&app.project, &structure))
        .unwrap_or_default();
    let boxes = app
        .selected_structure_fields()
        .map(trigger_boxes)
        .unwrap_or_default();
    let selected = app.audio_editor.selected_trigger_box;
    let mod_id = &app.project.manifest.id;
    let mut content = form_column()
        .child(render_help("Zonas que tocam na estrutura inteira:"))
        .children(render_zone_rows(app, zones, cx))
        .child(render_choice_button(
            "structure-audio-zone",
            "Adicionar zona de som",
            AudioChoiceTarget::StructureZone,
            cx,
        ))
        .child(render_help(
            "Caixas de som valem só em uma parte da estrutura e aparecem no desenho 3D:",
        ));
    for (index, trigger_box) in boxes.iter().enumerate() {
        let name = trigger_box
            .zone
            .as_deref()
            .or(trigger_box.on_enter.as_deref())
            .map_or("sem som", |name| strip_mod_prefix(name, mod_id));
        content = content.child(render_selectable_row(
            format!("trigger-box-{index}"),
            index == selected,
            move |this, cx| this.select_trigger_box(index, cx),
            format!("Caixa {} · {name}", index + 1),
            vec![
                render_icon_button(
                    &format!("trigger-box-remove-{index}"),
                    IconName::Close,
                    "Remover a caixa de som",
                    false,
                    true,
                    move |this: &mut VoxModStudioApp, _, cx| {
                        this.remove_trigger_box_from_structure(index, cx);
                    },
                    cx,
                )
                .into_any_element(),
            ],
            cx,
        ));
    }
    content = content.child(
        Button::new("trigger-box-add")
            .label("Adicionar caixa de som")
            .h(px(CONTROL_HEIGHT))
            .on_click(cx.listener(|this, _, _, cx| this.add_trigger_box_to_structure(cx))),
    );
    if let Some(trigger_box) = boxes.get(selected) {
        let choices = [
            (
                "Zona dentro da caixa",
                trigger_box.zone.as_deref(),
                "Nenhuma zona",
                AudioChoiceTarget::TriggerZone,
            ),
            (
                "Som ao entrar",
                trigger_box.on_enter.as_deref(),
                "Nenhum som",
                AudioChoiceTarget::TriggerSound("/on_enter"),
            ),
            (
                "Som ao sair",
                trigger_box.on_exit.as_deref(),
                "Nenhum som",
                AudioChoiceTarget::TriggerSound("/on_exit"),
            ),
        ];
        for (label, current, empty, target) in choices {
            content = content.child(render_labeled(
                label,
                render_choice_button(label, current.unwrap_or(empty), target, cx),
            ));
        }
        content = content.children(render_audio_numbers(app, AudioNumberScope::TriggerBox, cx));
    }
    render_audio_section(app, "structure-audio", "Áudio e caixas de som", content, cx)
}

pub(crate) fn render_animation_timeline(
    app: &VoxModStudioApp,
    duration: f32,
    progress: f32,
    markers: &[MobAnimAudioMarker],
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let entity = cx.entity().clone();
    let selected = app.audio_editor.selected_marker;
    div()
        .id("mob-anim-timeline")
        .relative()
        .flex_1()
        .h(px(TIMELINE_HEIGHT))
        .bg(studio_field())
        .overflow_hidden()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.seek_mob_animation(event.position, duration, cx);
            }),
        )
        .child(
            canvas(
                |bounds, _, _| bounds,
                move |_, bounds, _, cx| {
                    entity.update(cx, |this, _| this.audio_editor.timeline_bounds = bounds);
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(progress))
                .bg(studio_accent())
                .opacity(0.6),
        )
        .children(markers.iter().enumerate().map(|(index, marker)| {
            let position = (marker.time_seconds / duration.max(1e-3)).clamp(0.0, 1.0);
            div()
                .absolute()
                .left(relative(position))
                .top_0()
                .h_full()
                .w(px(if index == selected {
                    SELECTED_MARKER_WIDTH
                } else {
                    MARKER_WIDTH
                }))
                .bg(studio_text())
        }))
        .into_any_element()
}

fn render_marker_section(
    app: &VoxModStudioApp,
    mob: &str,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let mut content = form_column();
    if app.selected_mob_anim_index.is_none() {
        content = content.child(render_help(
            "Escolha uma animação para marcar em que instante cada som toca.",
        ));
        return render_audio_section(app, "mob-audio-markers", "Sons da animação", content, cx);
    }
    let markers = app.selected_clip_markers();
    let selected = app.audio_editor.selected_marker;
    let mod_id = &app.project.manifest.id;
    for (index, marker) in markers.iter().enumerate() {
        let mut actions = Vec::new();
        if let Some(sound) = app.marker_sound(mob, &marker.event) {
            actions.push(render_play_button(
                format!("marker-play-{index}"),
                sound,
                cx,
            ));
        }
        actions.push(
            render_icon_button(
                &format!("marker-remove-{index}"),
                IconName::Close,
                "Remover o marcador",
                false,
                true,
                move |this: &mut VoxModStudioApp, _, cx| this.remove_marker(index, cx),
                cx,
            )
            .into_any_element(),
        );
        let seconds = format!("{:.2} s", marker.time_seconds).replace('.', ",");
        content = content.child(render_selectable_row(
            format!("marker-{index}"),
            index == selected,
            move |this, cx| this.select_marker(index, cx),
            format!("{seconds} · {}", strip_mod_prefix(&marker.event, mod_id)),
            actions,
            cx,
        ));
    }
    content = content.child(
        Button::new("marker-add")
            .label("Marcar som neste instante")
            .h(px(CONTROL_HEIGHT))
            .on_click(cx.listener(|this, _, _, cx| this.add_marker(cx))),
    );
    if let Some(marker) = markers.get(selected) {
        content = content
            .child(render_labeled(
                "Som",
                render_choice_button(
                    "marker-sound",
                    strip_mod_prefix(&marker.event, mod_id),
                    AudioChoiceTarget::MarkerSound,
                    cx,
                ),
            ))
            .children(render_audio_numbers(app, AudioNumberScope::Marker, cx));
    }
    render_audio_section(app, "mob-audio-markers", "Sons da animação", content, cx)
}

fn render_binding_row(
    app: &VoxModStudioApp,
    label: &str,
    binding: Option<AudioBinding>,
    target: AudioChoiceTarget,
    cx: &mut Context<VoxModStudioApp>,
) -> AnyElement {
    let id = format!("audio-binding-{target:?}");
    let name = binding
        .as_ref()
        .and_then(|binding| app.project.sounds.get(binding.asset_index))
        .map_or("Sem som", |asset| asset.name());
    let origin = match binding.as_ref().map(|binding| &binding.origin) {
        None | Some(BindingOrigin::Direct) => String::new(),
        Some(BindingOrigin::Tag(tag)) => format!(" (pela tag {tag})"),
        Some(BindingOrigin::Default) => " (padrão)".to_string(),
    };
    let row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_1))
        .child(div().flex_1().min_w_0().child(render_choice_button(
            &id,
            &format!("{name}{origin}"),
            target,
            cx,
        )))
        .children(binding.map(|binding| {
            div()
                .flex()
                .flex_row()
                .gap(px(SPACE_1))
                .child(render_play_button(
                    format!("{id}-play"),
                    binding.asset_index,
                    cx,
                ))
                .child(render_open_button(
                    format!("{id}-open"),
                    binding.asset_index,
                    cx,
                ))
        }));
    render_labeled(label, row).into_any_element()
}

fn render_zone_rows(
    app: &VoxModStudioApp,
    zones: Vec<usize>,
    cx: &mut Context<VoxModStudioApp>,
) -> Vec<AnyElement> {
    zones
        .into_iter()
        .filter_map(|index| Some((index, app.project.sounds.get(index)?.name())))
        .map(|(index, name)| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(SPACE_2))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(studio_text())
                        .child(name.to_string()),
                )
                .child(render_play_button(format!("zone-play-{index}"), index, cx))
                .child(render_open_button(format!("zone-open-{index}"), index, cx))
                .into_any_element()
        })
        .collect()
}

fn render_play_button(id: String, index: usize, cx: &mut Context<VoxModStudioApp>) -> AnyElement {
    render_icon_button(
        &id,
        IconName::Play,
        "Ouvir",
        false,
        true,
        move |this: &mut VoxModStudioApp, _, cx| this.play_audio_asset(index, cx),
        cx,
    )
    .into_any_element()
}

fn render_open_button(id: String, index: usize, cx: &mut Context<VoxModStudioApp>) -> AnyElement {
    render_icon_button(
        &id,
        IconName::ChevronRight,
        "Abrir na aba Áudio",
        false,
        true,
        move |this: &mut VoxModStudioApp, window, cx| this.open_audio_asset(index, window, cx),
        cx,
    )
    .into_any_element()
}
