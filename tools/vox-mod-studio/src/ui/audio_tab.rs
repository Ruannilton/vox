use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::audio_model::AudioAssetKind;
use crate::item_folders::FolderCollection;
use crate::ui::app_shell::{ListCollectionKind, ListContextMenu, VoxModStudioApp};
use crate::ui::audio_form::{render_audio_form, render_selectable_row};
use crate::ui::controls::{
    ListPanelEntry, ListPanelRow, render_bottom_dock, render_error_text,
    render_foldered_list_panel, render_icon_button, render_segmented,
    render_vertical_resize_handle, render_workspace_toolbar,
};
use crate::ui::folder_list::{folder_actions, foldered_entries};
use crate::ui::theme::{
    CONTROL_HEIGHT, SPACE_1, SPACE_2, SPACE_3, studio_accent, studio_border, studio_field,
    studio_surface, studio_text,
};
use crate::ui::wfc_inspector::render_help;

const KIND_OPTIONS: [(&str, &str); 4] = [
    ("event", "Eventos"),
    ("material", "Materiais"),
    ("zone", "Zonas"),
    ("patch", "Gerados"),
];
const SPACE_OPTIONS: [(&str, &str); 4] = [
    ("open", "Aberto"),
    ("room", "Sala"),
    ("cave", "Caverna"),
    ("underwater", "Submerso"),
];
const WAVEFORM_HEIGHT: f32 = 160.0;
const QUIETEST_FULL_PEAK: f32 = 0.05;

pub(crate) fn render_audio_tab(
    app: &mut VoxModStudioApp,
    window: &mut Window,
    cx: &mut Context<VoxModStudioApp>,
) -> impl IntoElement {
    let nav_width = app.layout_prefs.nav_width;
    let inspector_width = app.layout_prefs.inspector_width;
    let is_inspector_collapsed = app.effective_inspector_collapsed(window);
    let dock_height = app.effective_dock_height(window);
    let is_dock_collapsed = app.layout_prefs.dock_collapsed;
    let selected_asset = app.selected_audio().cloned();
    let import_button = Button::new("audio-import-sample")
        .label("Importar .ogg")
        .h(px(CONTROL_HEIGHT))
        .on_click(cx.listener(|this, _, window, cx| this.import_sound_samples(window, cx)));

    let mut root = div()
        .flex()
        .flex_row()
        .size_full()
        .overflow_hidden()
        .child(
            div()
                .w(px(nav_width))
                .h_full()
                .flex_none()
                .child(render_audio_list(app, cx)),
        )
        .child(render_vertical_resize_handle(
            "audio-nav-resize",
            |this: &mut VoxModStudioApp, start_x, _, _| this.start_nav_resize(start_x),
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
                .child(render_preview_toolbar(app, cx))
                .child(render_preview(app, cx))
                .child(render_bottom_dock(
                    "audio-samples",
                    "Amostras",
                    dock_height,
                    is_dock_collapsed,
                    import_button,
                    render_samples(app, cx),
                    |this: &mut VoxModStudioApp, start_y, _, _| this.start_dock_resize(start_y),
                    |this, _, cx| this.toggle_dock_collapsed(cx),
                    cx,
                )),
        );
    if !is_inspector_collapsed {
        root = root
            .child(render_vertical_resize_handle(
                "audio-inspector-resize",
                |this: &mut VoxModStudioApp, start_x, _, _| this.start_inspector_resize(start_x),
                cx,
            ))
            .child(
                div()
                    .id("audio-form-scroll")
                    .flex()
                    .flex_col()
                    .w(px(inspector_width))
                    .h_full()
                    .flex_none()
                    .bg(studio_surface())
                    .overflow_y_scroll()
                    .when_some(selected_asset, |panel, asset| {
                        panel.child(render_audio_form(app, &asset, cx))
                    }),
            );
    }
    root
}

fn render_audio_list(app: &VoxModStudioApp, cx: &mut Context<VoxModStudioApp>) -> AnyElement {
    let editor = &app.audio_editor;
    let filter = editor.filter_input.read(cx).value().to_lowercase();
    let has_filter = !filter.is_empty();
    let assets = || {
        app.project
            .sounds
            .iter()
            .enumerate()
            .filter(|(_, asset)| asset.kind() == editor.kind)
    };
    let rows = assets()
        .filter(|(_, asset)| asset.name().to_lowercase().contains(&filter))
        .map(|(index, asset)| ListPanelRow {
            index,
            label: asset.item_name().to_string(),
            badge: None,
            thumbnail: None,
            swatch: None,
            selected: index == editor.selected,
        })
        .collect();
    let mut entries = foldered_entries(app, FolderCollection::Sounds, rows, has_filter);
    for entry in &mut entries {
        if let ListPanelEntry::Item { row, .. } = entry
            && let Some(asset) = app.project.sounds.get(row.index)
        {
            row.label = asset.name().to_string();
        }
    }
    let kind_position = AudioAssetKind::ALL
        .iter()
        .position(|&kind| kind == editor.kind)
        .unwrap_or(0);
    div()
        .flex()
        .flex_col()
        .size_full()
        .bg(studio_surface())
        .child(div().flex_none().p(px(SPACE_2)).child(render_segmented(
            "audio-kind",
            &KIND_OPTIONS,
            kind_position,
            |this: &mut VoxModStudioApp, index, _, cx| {
                this.select_audio_kind(AudioAssetKind::ALL[index], cx);
            },
            cx,
        )))
        .child(div().flex_1().min_h_0().child(render_foldered_list_panel(
            "audio",
            "Áudio",
            assets().count(),
            "Novo item",
            &editor.filter_input,
            if has_filter {
                "Nenhum item corresponde ao filtro."
            } else {
                "Nada aqui ainda. Use o + para criar."
            },
            entries,
            has_filter,
            |this: &mut VoxModStudioApp, _, cx| this.add_audio_asset(cx),
            |this, index, _, cx| this.select_audio(index, cx),
            |this, index, pos, _, cx| {
                this.select_audio(index, cx);
                this.active_popover = None;
                this.list_context_menu = Some(ListContextMenu {
                    kind: ListCollectionKind::Sounds,
                    index,
                    pos,
                });
            },
            folder_actions(FolderCollection::Sounds),
            cx,
        )))
        .into_any_element()
}

fn render_preview_toolbar(app: &VoxModStudioApp, cx: &mut Context<VoxModStudioApp>) -> AnyElement {
    render_workspace_toolbar(
        div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .gap(px(SPACE_2))
            .child(render_icon_button(
                "audio-play",
                IconName::Play,
                "Ouvir (cada clique usa a próxima variação)",
                false,
                false,
                |this: &mut VoxModStudioApp, _, cx| this.play_selected_audio(cx),
                cx,
            ))
            .child(render_icon_button(
                "audio-stop",
                IconName::Square,
                "Parar",
                false,
                false,
                |this: &mut VoxModStudioApp, _, cx| this.stop_audio_preview(cx),
                cx,
            ))
            .child(render_help("Ouvir em"))
            .child(render_segmented(
                "audio-space",
                &SPACE_OPTIONS,
                app.audio_editor.space_index,
                |this: &mut VoxModStudioApp, index, _, cx| {
                    this.audio_editor.space_index = index;
                    this.audio_editor.request_sync();
                    cx.notify();
                },
                cx,
            ))
            .child(
                Checkbox::new("audio-behind-wall")
                    .label("Atrás de uma parede")
                    .checked(app.audio_editor.is_behind_wall)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.audio_editor.is_behind_wall = *checked;
                        this.audio_editor.request_sync();
                        cx.notify();
                    })),
            ),
    )
    .into_any_element()
}

fn render_preview(app: &VoxModStudioApp, cx: &mut Context<VoxModStudioApp>) -> AnyElement {
    let waveform = app.audio_editor.waveform.clone();
    let seconds = format!("{:.2} s", waveform.seconds).replace('.', ",");
    let has_sound = !waveform.peaks.is_empty();
    let title = app.selected_audio().map_or_else(
        || "Crie um item na lista ao lado para começar.".to_string(),
        |asset| format!("{} · {}", asset.kind().singular(), asset.name()),
    );
    let highest_peak = waveform
        .peaks
        .iter()
        .copied()
        .fold(QUIETEST_FULL_PEAK, f32::max);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .justify_center()
        .p(px(SPACE_3))
        .gap(px(SPACE_2))
        .bg(studio_field())
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .text_sm()
                .text_color(studio_text())
                .child(title)
                .when(has_sound, |row| {
                    row.child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(seconds),
                    )
                }),
        )
        .child(
            div()
                .w_full()
                .h(px(WAVEFORM_HEIGHT))
                .flex_none()
                .border_1()
                .border_color(studio_border())
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let column_width =
                                f32::from(bounds.size.width) / waveform.peaks.len().max(1) as f32;
                            let full_height = f32::from(bounds.size.height);
                            for (column, peak) in waveform.peaks.iter().enumerate() {
                                let height = (peak / highest_peak * full_height).max(1.0);
                                let origin = point(
                                    bounds.origin.x + px(column as f32 * column_width),
                                    bounds.origin.y + px((full_height - height) * 0.5),
                                );
                                let bar = Bounds {
                                    origin,
                                    size: size(px(column_width.max(1.0)), px(height)),
                                };
                                window.paint_quad(gpui::fill(bar, studio_accent()));
                            }
                        },
                    )
                    .size_full(),
                ),
        )
        .children(
            app.audio_editor
                .preview_error
                .as_deref()
                .map(render_error_text),
        )
        .child(render_help(
            "O desenho mostra o som com o ambiente escolhido. A altura se ajusta ao ponto mais alto.",
        ))
        .into_any_element()
}

fn render_samples(app: &VoxModStudioApp, cx: &mut Context<VoxModStudioApp>) -> AnyElement {
    let samples = &app.project.sound_samples;
    div()
        .id("audio-samples-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap(px(SPACE_1))
        .overflow_y_scroll()
        .when(samples.is_empty(), |list| {
            list.child(render_help(
                "Nenhuma amostra. Importe arquivos Ogg Vorbis ou use sons gerados.",
            ))
        })
        .children(samples.iter().enumerate().map(|(index, sample)| {
            let kibibytes = sample.data.len().div_ceil(1024);
            let actions = vec![
                render_icon_button(
                    &format!("audio-sample-play-{index}"),
                    IconName::Play,
                    "Ouvir a amostra",
                    false,
                    true,
                    move |this: &mut VoxModStudioApp, _, cx| this.play_sound_sample(index, cx),
                    cx,
                )
                .into_any_element(),
                render_icon_button(
                    &format!("audio-sample-delete-{index}"),
                    IconName::Close,
                    "Remover a amostra do mod",
                    false,
                    true,
                    move |this: &mut VoxModStudioApp, _, cx| this.delete_sound_sample(index, cx),
                    cx,
                )
                .into_any_element(),
            ];
            render_selectable_row(
                format!("audio-sample-{index}"),
                false,
                move |this, cx| this.play_sound_sample(index, cx),
                format!("{} · {kibibytes} KB", sample.name()),
                actions,
                cx,
            )
        }))
        .into_any_element()
}
