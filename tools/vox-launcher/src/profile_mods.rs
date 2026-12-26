use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::{Disableable, Icon};
use gpui_kit::*;
use vox_desktop_ui::controls::{
    SearchableOption, create_searchable_select, sync_searchable_select,
};
use vox_desktop_ui::theme::{
    CONTROL_HEIGHT, ICON_SIZE, RADIUS_PANEL, SPACE_1, SPACE_2, SPACE_3, studio_border,
    studio_danger, studio_muted, studio_surface,
};
use vox_launcher_core::{
    ModLibrary, MoveDirection, ProfileModRow, StoredProfile, disable_mod, enable_mod, move_mod,
    profile_problems, profile_rows, select_version,
};

use crate::app::{LauncherApp, TEXT_SMALL, render_note};
use crate::runtime::PackStatus;

const VERSION_SELECT_WIDTH: f32 = 120.0;

pub(crate) struct VersionSelect {
    state: Entity<SelectState<SearchableVec<SearchableOption>>>,
    versions: Vec<String>,
    selected: String,
    _subscription: Subscription,
}

impl LauncherApp {
    pub(crate) fn refresh_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stored = self
            .selected_profile
            .as_deref()
            .and_then(|slug| self.store.find(slug));
        match stored {
            Some(stored) => {
                self.rows = profile_rows(&stored.profile, &self.library);
                self.problems = profile_problems(&stored.profile, &self.library);
                let slug = stored.slug.clone();
                self.pack_status = self.pack_status_of(&slug);
            }
            None => {
                self.rows = Vec::new();
                self.problems = Vec::new();
                self.pack_status = PackStatus::Unavailable;
            }
        }
        self.sync_version_selects(window, cx);
    }

    pub(crate) fn edit_profile(
        &mut self,
        slug: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut StoredProfile, &ModLibrary) -> Option<String>,
    ) {
        if self.is_running(slug) {
            self.report_error("Feche o jogo para alterar este perfil.");
            cx.notify();
            return;
        }
        let Some(mut stored) = self.store.find(slug).cloned() else {
            return;
        };
        let message = edit(&mut stored, &self.library);
        match self.store.save(&self.paths, &stored) {
            Ok(()) => {
                self.build_errors.remove(slug);
                if let Some(message) = message {
                    self.report_info(message);
                }
            }
            Err(error) => self.report_error(error.to_string()),
        }
        self.refresh_profile(window, cx);
        cx.notify();
    }

    pub(crate) fn render_profile_mods(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_col().gap(px(SPACE_2)).child(render_note(
            "Quando dois mods alteram a mesma coisa, vale o que estiver mais abaixo na lista.",
            studio_muted(),
        ));
        if self.rows.is_empty() {
            list = list.child(render_note(
                "Nenhum mod instalado. Importe um arquivo .vmod.",
                studio_muted(),
            ));
        }
        for (index, row) in self.rows.iter().enumerate() {
            list = list.child(self.render_mod_row(index, row, cx));
        }
        list.into_any_element()
    }

    fn sync_version_selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows: Vec<(String, Vec<String>, String)> = self
            .rows
            .iter()
            .map(|row| {
                (
                    row.id.clone(),
                    row.versions.clone(),
                    row.selected_version.clone(),
                )
            })
            .collect();
        self.version_selects
            .retain(|id, _| rows.iter().any(|(row_id, _, _)| row_id == id));
        for (id, versions, selected) in rows {
            if let Some(existing) = self.version_selects.get_mut(&id) {
                if existing.versions != versions || existing.selected != selected {
                    sync_searchable_select(
                        &existing.state,
                        Some(version_options(&versions)),
                        Some(&selected),
                        window,
                        cx,
                    );
                    existing.versions = versions;
                    existing.selected = selected;
                }
                continue;
            }
            let state =
                create_searchable_select(version_options(&versions), Some(&selected), window, cx);
            let identifier = id.clone();
            let subscription = cx.subscribe_in(
                &state,
                window,
                move |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, window, cx| {
                    let SelectEvent::Confirm(value) = event;
                    let (Some(version), Some(slug)) =
                        (value.clone(), this.selected_profile.clone())
                    else {
                        return;
                    };
                    this.edit_profile(&slug, window, cx, |stored, _| {
                        select_version(&mut stored.profile, &identifier, &version);
                        None
                    });
                },
            );
            self.version_selects.insert(
                id,
                VersionSelect {
                    state,
                    versions,
                    selected,
                    _subscription: subscription,
                },
            );
        }
    }

    fn render_mod_row(
        &self,
        index: usize,
        row: &ProfileModRow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locked_profile = self
            .selected_profile
            .as_deref()
            .is_some_and(|slug| self.is_running(slug));
        let version_missing = !row.versions.contains(&row.selected_version);
        let identifier = row.id.clone();
        let checkbox = Checkbox::new(SharedString::from(format!("mod-enabled-{}", row.id)))
            .checked(row.enabled)
            .disabled(row.locked || locked_profile)
            .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                this.toggle_mod(&identifier, *checked, window, cx);
            }));

        let mut line = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(SPACE_2))
            .min_h(px(CONTROL_HEIGHT))
            .child(checkbox)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(row.name.clone()),
            )
            .child(div().text_color(studio_muted()).child(row.id.clone()));

        match self.version_selects.get(&row.id) {
            Some(select) if row.versions.len() > 1 || version_missing => {
                line = line.child(
                    div().w(px(VERSION_SELECT_WIDTH)).flex_none().child(
                        Select::new(&select.state)
                            .placeholder(format!("{} (ausente)", row.selected_version))
                            .search_placeholder("Pesquisar…")
                            .disabled(locked_profile),
                    ),
                );
            }
            _ => {
                line = line.child(
                    div()
                        .text_color(studio_muted())
                        .child(format!("· {}", row.selected_version)),
                );
            }
        }
        line = line.child(div().flex_1());

        if let Some(newer) = &row.newer_version {
            line = line.child(
                div()
                    .text_size(px(TEXT_SMALL))
                    .text_color(studio_muted())
                    .child(format!("{newer} instalada")),
            );
        }
        if row.locked {
            line = line.child(
                div()
                    .text_size(px(TEXT_SMALL))
                    .text_color(studio_muted())
                    .child("sempre ativo"),
            );
        } else {
            let in_profile = self.profile_position(&row.id);
            for (direction, icon, suffix, tooltip) in [
                (
                    MoveDirection::Up,
                    IconName::ChevronUp,
                    "up",
                    "Mover para cima",
                ),
                (
                    MoveDirection::Down,
                    IconName::ChevronDown,
                    "down",
                    "Mover para baixo",
                ),
            ] {
                let available = in_profile.is_some_and(|(position, length)| match direction {
                    MoveDirection::Up => position > 1,
                    MoveDirection::Down => position + 1 < length,
                });
                let identifier = row.id.clone();
                line = line.child(
                    Button::new(SharedString::from(format!("mod-{suffix}-{}", row.id)))
                        .icon(Icon::new(icon).size(px(ICON_SIZE)))
                        .tooltip(tooltip)
                        .h(px(CONTROL_HEIGHT))
                        .w(px(CONTROL_HEIGHT))
                        .disabled(!available || locked_profile)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let Some(slug) = this.selected_profile.clone() else {
                                return;
                            };
                            this.edit_profile(&slug, window, cx, |stored, _| {
                                move_mod(&mut stored.profile, &identifier, direction);
                                None
                            });
                        })),
                );
            }
        }

        let mut card = div()
            .id(("profile-mod", index))
            .flex()
            .flex_col()
            .gap(px(SPACE_1))
            .px(px(SPACE_3))
            .py(px(SPACE_2))
            .rounded(px(RADIUS_PANEL))
            .border_1()
            .border_color(studio_border())
            .hover(|style| style.bg(studio_surface()))
            .child(line);
        for (note, is_problem) in self.dependency_notes(row) {
            let color = if is_problem {
                studio_danger()
            } else {
                studio_muted()
            };
            card = card.child(render_note(note, color));
        }
        card.into_any_element()
    }

    fn dependency_notes(&self, row: &ProfileModRow) -> Vec<(String, bool)> {
        let mut notes: Vec<(String, bool)> = row
            .problems
            .iter()
            .map(|problem| (problem.to_string(), true))
            .collect();
        let Some(installed) = self.library.find(&row.id, &row.selected_version) else {
            return notes;
        };
        if installed.dependencies.is_empty() || !notes.is_empty() {
            return notes;
        }
        let missing: Vec<&str> = installed
            .dependencies
            .iter()
            .filter(|dependency| self.library.latest(dependency).is_none())
            .map(String::as_str)
            .collect();
        if missing.is_empty() {
            notes.push((
                format!("precisa de {}", installed.dependencies.join(", ")),
                false,
            ));
        } else {
            notes.push((format!("falta instalar: {}", missing.join(", ")), true));
        }
        notes
    }

    fn profile_position(&self, id: &str) -> Option<(usize, usize)> {
        let slug = self.selected_profile.as_deref()?;
        let mods = &self.store.find(slug)?.profile.mods;
        let position = mods.iter().position(|entry| entry.id == id)?;
        Some((position, mods.len()))
    }

    fn toggle_mod(&mut self, id: &str, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.selected_profile.clone() else {
            return;
        };
        self.edit_profile(&slug, window, cx, |stored, library| {
            if enabled {
                let outcome = enable_mod(&mut stored.profile, library, id);
                let mut messages = Vec::new();
                if !outcome.enabled_dependencies.is_empty() {
                    messages.push(format!(
                        "Ativados junto: {}.",
                        outcome.enabled_dependencies.join(", ")
                    ));
                }
                if !outcome.missing_dependencies.is_empty() {
                    messages.push(format!(
                        "Falta instalar: {}.",
                        outcome.missing_dependencies.join(", ")
                    ));
                }
                (!messages.is_empty()).then(|| messages.join(" "))
            } else {
                match disable_mod(&mut stored.profile, library, id) {
                    Ok(dependents) if dependents.is_empty() => None,
                    Ok(dependents) => Some(format!(
                        "Ainda dependem de '{id}': {}. Desative-os ou reative '{id}' para montar o pacote.",
                        dependents.join(", ")
                    )),
                    Err(error) => Some(error.to_string()),
                }
            }
        });
    }
}

fn version_options(versions: &[String]) -> Vec<SearchableOption> {
    versions
        .iter()
        .map(|version| SearchableOption::new(version.clone(), version.clone()))
        .collect()
}
