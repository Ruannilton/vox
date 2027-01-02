use gpui_kit::component::Disableable;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::*;
use vox_config::preset_label;
use vox_desktop_ui::controls::{ListPanelRow, render_list_panel, render_workspace_toolbar};
use vox_desktop_ui::theme::{
    CONTROL_HEIGHT, SPACE_2, SPACE_3, SPACE_4, studio_border, studio_danger, studio_muted,
    studio_text,
};
use vox_launcher_core::GameBuild;

use crate::app::{
    LauncherApp, ProfileTab, TEXT_SMALL, counted, render_note, render_property,
    render_section_title, render_tab_switch,
};
use crate::dialogs::{Modal, ProfileMenu};
use crate::profile_settings::AUTOMATIC_QUALITY_LABEL;
use crate::runtime::PackStatus;

const BUILD_ERROR_HEIGHT: f32 = 200.0;

struct ProfileEntry {
    slug: String,
    label: String,
    readable: bool,
}

impl LauncherApp {
    pub(crate) fn profiles_context(&self) -> String {
        let selected = self
            .selected_profile
            .as_deref()
            .and_then(|slug| self.store.find(slug));
        match selected {
            Some(stored) => format!(
                "Perfil {} · {}",
                stored.profile.name,
                counted(
                    self.rows.iter().filter(|row| row.enabled).count(),
                    "mod ativo",
                    "mods ativos",
                )
            ),
            None => "Nenhum perfil selecionado".to_string(),
        }
    }

    pub(crate) fn render_profile_navigation(&self, cx: &mut Context<Self>) -> AnyElement {
        let filter = filter_text(&self.profile_filter, cx);
        let entries = self.profile_entries();
        let count = entries.len();
        let rows: Vec<ListPanelRow> = entries
            .into_iter()
            .enumerate()
            .filter(|(_, entry)| entry.label.to_lowercase().contains(&filter))
            .map(|(index, entry)| ListPanelRow {
                index,
                selected: self.selected_profile.as_deref() == Some(entry.slug.as_str()),
                swatch: (!entry.readable).then(studio_danger),
                label: entry.label,
                badge: None,
                thumbnail: None,
            })
            .collect();
        let has_filter = !filter.is_empty();
        let empty_message = if has_filter {
            "Nenhum perfil corresponde. Limpar filtro."
        } else {
            "Nenhum perfil. Crie um no botão +."
        };
        let panel = render_list_panel(
            "profiles",
            "Perfis",
            count,
            "Criar perfil",
            &self.profile_filter,
            empty_message,
            rows,
            has_filter,
            |this: &mut Self, window, cx| {
                this.open_name_modal(Modal::CreateProfile, String::new(), window, cx);
            },
            |this: &mut Self, index, window, cx| {
                if let Some(entry) = this.profile_entries().into_iter().nth(index) {
                    this.select_profile(entry.slug, window, cx);
                }
            },
            |this: &mut Self, index, position, window, cx| {
                if let Some(entry) = this.profile_entries().into_iter().nth(index) {
                    this.select_profile(entry.slug.clone(), window, cx);
                    this.profile_menu = Some(ProfileMenu {
                        slug: entry.slug,
                        position,
                    });
                }
            },
            cx,
        )
        .into_any_element();

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(div().flex_1().min_h_0().child(panel))
            .child(
                div().flex().p(px(SPACE_2)).child(
                    Button::new("profiles-refresh")
                        .label("Atualizar")
                        .h(px(CONTROL_HEIGHT))
                        .w_full()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reload(window, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    pub(crate) fn render_profile_workspace(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(slug) = self.selected_profile.as_deref() else {
            return render_empty_workspace("Crie um perfil para começar.");
        };
        if let Some(entry) = self
            .store
            .unreadable()
            .iter()
            .find(|entry| entry.slug == slug)
        {
            return render_empty_workspace(entry.reason.clone());
        }
        let action = match self.profile_tab {
            ProfileTab::Worlds => self.render_new_world_button(slug, cx),
            ProfileTab::Mods => Button::new("import-into-profile")
                .label("Importar mod…")
                .h(px(CONTROL_HEIGHT))
                .disabled(self.building.is_some())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.choose_mod_to_import(window, cx);
                })),
            ProfileTab::Settings => Button::new("restore-settings")
                .label("Restaurar padrão")
                .h(px(CONTROL_HEIGHT))
                .disabled(self.is_profile_locked(slug))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.restore_default_settings(window, cx);
                })),
            ProfileTab::Launch => Button::new("restore-launch")
                .label("Restaurar padrão")
                .h(px(CONTROL_HEIGHT))
                .disabled(self.is_profile_locked(slug))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.restore_default_launch(window, cx);
                })),
        };
        let toolbar = render_workspace_toolbar(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .items_center()
                .justify_between()
                .gap(px(SPACE_2))
                .child(render_tab_switch(self.profile_tab, cx))
                .child(action),
        )
        .into_any_element();
        let content = match self.profile_tab {
            ProfileTab::Worlds => self.render_profile_worlds(cx),
            ProfileTab::Mods => self.render_profile_mods(cx),
            ProfileTab::Settings => self.render_profile_settings(cx),
            ProfileTab::Launch => self.render_profile_launch(cx),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(toolbar)
            .child(
                div()
                    .id("profile-content")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(SPACE_4))
                    .gap(px(SPACE_2))
                    .child(content),
            )
            .into_any_element()
    }

    pub(crate) fn render_profile_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(stored) = self
            .selected_profile
            .as_deref()
            .and_then(|slug| self.store.find(slug))
        else {
            return div()
                .flex()
                .flex_col()
                .gap(px(SPACE_3))
                .child(render_note("Nenhum perfil selecionado.", studio_muted()))
                .children(self.render_device_problems())
                .into_any_element();
        };
        let active = self.rows.iter().filter(|row| row.enabled).count();
        let quality = self
            .settings
            .saved()
            .map(|configuration| {
                if configuration.quality_selected_by_player {
                    preset_label(configuration.detect_quality_preset())
                } else {
                    AUTOMATIC_QUALITY_LABEL
                }
            })
            .unwrap_or("Indisponível");
        let mut inspector = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_3))
            .child(render_section_title(stored.profile.name.clone()))
            .child(render_property(
                "Mods ativos",
                format!("{active} de {}", self.rows.len()),
                studio_text(),
            ))
            .child(render_property("Qualidade", quality, studio_text()))
            .child(render_property(
                "Build",
                match stored.profile.launch.build {
                    GameBuild::Standard => "Padrão",
                    GameBuild::Debug => "Debug",
                },
                studio_text(),
            ))
            .child(render_property(
                "Pacote",
                self.pack_status.label(),
                self.pack_status.color(),
            ))
            .child(
                Button::new("build-pack")
                    .label(if self.is_building(&stored.slug) {
                        "Montando…"
                    } else {
                        "Montar pacote"
                    })
                    .h(px(CONTROL_HEIGHT))
                    .w_full()
                    .disabled(!self.can_build())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.build_selected(window, cx);
                    })),
            );
        if self.is_running(&stored.slug) {
            inspector = inspector.child(render_note(
                "O jogo está aberto: este perfil fica bloqueado até ele fechar.",
                studio_muted(),
            ));
        }

        inspector = inspector.children(self.render_device_problems());

        let mut problems = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .pt(px(SPACE_3))
            .border_t_1()
            .border_color(studio_border())
            .child(render_section_title("Problemas"));
        for problem in &self.problems {
            problems = problems.child(render_note(problem.to_string(), studio_danger()));
        }
        if let PackStatus::Failed(error) = &self.pack_status {
            problems = problems.child(
                div()
                    .id("build-error")
                    .max_h(px(BUILD_ERROR_HEIGHT))
                    .overflow_y_scroll()
                    .text_size(px(TEXT_SMALL))
                    .text_color(studio_danger())
                    .child(error.clone()),
            );
        } else if self.problems.is_empty() {
            problems = problems.child(render_note("Nenhum nos mods ativos.", studio_muted()));
        }
        inspector = inspector.child(problems);

        if self.profile_tab == ProfileTab::Settings {
            inspector = inspector
                .child(self.render_consumption_totals())
                .child(render_note(
                    "As mudanças valem só para este perfil. O que você salvar dentro do jogo também aparece aqui.",
                    studio_muted(),
                ));
        }
        inspector.into_any_element()
    }

    fn render_device_problems(&self) -> Option<Div> {
        if self.device_problems.is_empty() {
            return None;
        }
        let notes = self
            .device_problems
            .iter()
            .map(|problem| render_note(problem.clone(), studio_danger()));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_2))
                .pt(px(SPACE_3))
                .border_t_1()
                .border_color(studio_border())
                .child(render_section_title("Placa de vídeo"))
                .children(notes),
        )
    }

    fn profile_entries(&self) -> Vec<ProfileEntry> {
        let readable = self.store.profiles().iter().map(|stored| ProfileEntry {
            slug: stored.slug.clone(),
            label: stored.profile.name.clone(),
            readable: true,
        });
        let unreadable = self.store.unreadable().iter().map(|entry| ProfileEntry {
            slug: entry.slug.clone(),
            label: format!("{} · ilegível", entry.slug),
            readable: false,
        });
        readable.chain(unreadable).collect()
    }
}

pub(crate) fn filter_text(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_lowercase()
}

pub(crate) fn render_empty_workspace(message: impl Into<SharedString>) -> AnyElement {
    div()
        .flex()
        .size_full()
        .items_center()
        .justify_center()
        .p(px(SPACE_4))
        .text_color(studio_muted())
        .child(message.into())
        .into_any_element()
}
