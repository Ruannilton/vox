use std::path::PathBuf;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::*;
use vox_desktop_ui::theme::{
    CONTROL_HEIGHT, RADIUS_CONTROL, RADIUS_PANEL, SPACE_1, SPACE_2, SPACE_4, studio_bg,
    studio_border, studio_danger, studio_field, studio_muted, studio_surface,
};
use vox_launcher_core::{
    InstalledMod, ModVersionKey, SystemTrash, WorldLocation, WorldStore, enable_mod, remove_mod,
    select_version,
};

use crate::app::{
    LauncherApp, MONOSPACE_FONT, TEXT_SMALL, counted, render_note, render_section_title,
};
use crate::mods_screen::ModSelection;
use crate::worlds_screen::{delete_profile_message, delete_world_message};

const MODAL_WIDTH: f32 = 440.0;
const FAILURE_MODAL_WIDTH: f32 = 720.0;
const LOG_HEIGHT: f32 = 320.0;
const MENU_WIDTH: f32 = 160.0;
const BACKDROP_OPACITY: f32 = 0.8;

pub(crate) enum Modal {
    CreateProfile,
    RenameProfile {
        slug: String,
    },
    DuplicateProfile {
        slug: String,
    },
    DeleteProfile {
        slug: String,
        name: String,
        worlds: usize,
        chosen_directory: Option<PathBuf>,
    },
    MoveWorlds {
        slug: String,
        saves_directory: Option<PathBuf>,
        current: PathBuf,
        destination: PathBuf,
        worlds: usize,
        shared_with: Vec<String>,
    },
    NewWorld {
        slug: String,
        play_after: bool,
    },
    DeleteWorld {
        slug: String,
        folder: String,
        name: String,
    },
    ConfirmWorldMods {
        slug: String,
        folder: String,
        lines: Vec<String>,
    },
    ReplaceMod {
        source: PathBuf,
        key: ModVersionKey,
    },
    RemoveMod {
        installed: InstalledMod,
        profiles: Vec<String>,
    },
    AddToProfile {
        key: ModVersionKey,
    },
    GameFailure {
        code: String,
        log_tail: Vec<String>,
    },
}

impl Modal {
    pub(crate) fn asks_name(&self) -> bool {
        matches!(
            self,
            Modal::CreateProfile
                | Modal::RenameProfile { .. }
                | Modal::DuplicateProfile { .. }
                | Modal::NewWorld { .. }
        )
    }
}

pub(crate) struct ProfileMenu {
    pub(crate) slug: String,
    pub(crate) position: Point<Pixels>,
}

impl LauncherApp {
    pub(crate) fn open_name_modal(
        &mut self,
        modal: Modal,
        initial_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name_input.update(cx, |input, cx| {
            input.set_value(initial_name, window, cx);
        });
        self.name_input.read(cx).focus_handle(cx).focus(window, cx);
        self.profile_menu = None;
        self.modal = Some(modal);
        cx.notify();
    }

    pub(crate) fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal.take().is_some() {
            self.focus_handle.focus(window, cx);
        }
    }

    pub(crate) fn open_add_to_profile(&mut self) {
        if let Some(ModSelection::Installed { id, version }) = self.mods.selection.clone() {
            self.modal = Some(Modal::AddToProfile {
                key: ModVersionKey { id, version },
            });
        }
    }

    pub(crate) fn open_remove_mod(&mut self) {
        let installed = match &self.mods.selection {
            Some(ModSelection::Installed { id, version }) => {
                self.library.find(id, version).cloned()
            }
            _ => None,
        };
        if let Some(installed) = installed {
            let profiles = self.profiles_using(&installed.key.id, &installed.key.version);
            self.modal = Some(Modal::RemoveMod {
                installed,
                profiles,
            });
        }
    }

    pub(crate) fn confirm_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.modal.take() else {
            return;
        };
        let name = self.name_input.read(cx).value().to_string();
        match modal {
            Modal::CreateProfile => match self.store.create(&self.paths, &name) {
                Ok(slug) => self.select_profile(slug, window, cx),
                Err(error) => {
                    self.report_error(error.to_string());
                    self.modal = Some(Modal::CreateProfile);
                }
            },
            Modal::RenameProfile { slug } => {
                if let Some(reason) = self.lock_reason(&slug) {
                    self.report_error(reason);
                } else if let Err(error) = self.store.rename(&self.paths, &slug, &name) {
                    self.report_error(error.to_string());
                    self.modal = Some(Modal::RenameProfile { slug });
                } else {
                    self.refresh_profile(window, cx);
                }
            }
            Modal::DuplicateProfile { slug } => {
                match self.store.duplicate(&self.paths, &slug, &name) {
                    Ok(new_slug) => self.select_profile(new_slug, window, cx),
                    Err(error) => {
                        self.report_error(error.to_string());
                        self.modal = Some(Modal::DuplicateProfile { slug });
                    }
                }
            }
            Modal::DeleteProfile { slug, .. } => {
                if self.is_profile_locked(&slug) || self.is_building(&slug) {
                    self.report_error("Este perfil está em uso. Aguarde para excluir.");
                } else {
                    match self.store.delete(&self.paths, &slug, &SystemTrash) {
                        Ok(()) => {
                            self.build_errors.remove(&slug);
                            self.preferences.last_worlds.remove(&slug);
                            self.save_preferences();
                            self.reload(window, cx);
                        }
                        Err(error) => self.report_error(error.to_string()),
                    }
                }
            }
            Modal::MoveWorlds {
                slug,
                saves_directory,
                ..
            } => {
                self.start_moving_worlds(slug, saves_directory, window, cx);
            }
            Modal::NewWorld { slug, play_after } => {
                self.create_world(slug, play_after, window, cx);
            }
            Modal::DeleteWorld { slug, folder, .. } => self.delete_world(&slug, &folder),
            Modal::ConfirmWorldMods { slug, folder, .. } => {
                self.launch_world(slug, folder, window, cx);
            }
            Modal::ReplaceMod { source, .. } => {
                self.import_mod_file(source, true, window, cx);
            }
            Modal::RemoveMod { installed, .. } => {
                if self.building.is_some() {
                    self.report_error("Aguarde a montagem terminar para remover mods.");
                } else {
                    match remove_mod(&installed) {
                        Ok(()) => {
                            self.build_errors.clear();
                            self.report_info(format!(
                                "Removido: {} {}.",
                                installed.key.id, installed.key.version
                            ));
                            self.reload(window, cx);
                        }
                        Err(error) => self.report_error(error.to_string()),
                    }
                }
            }
            Modal::AddToProfile { .. } | Modal::GameFailure { .. } => {}
        }
        if self.modal.is_none() {
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn render_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(modal) = &self.modal {
            return Some(self.render_modal(modal, cx));
        }
        if let Some(menu) = &self.profile_menu {
            return Some(self.render_profile_menu(menu, cx));
        }
        if let Some(menu) = &self.world_menu {
            return Some(self.render_world_menu(menu, cx));
        }
        self.settings
            .limits_popover
            .as_ref()
            .map(|(text, position)| render_limits_popover(text.clone(), *position, cx))
    }

    fn add_to_profile(
        &mut self,
        slug: &str,
        key: &ModVersionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.modal = None;
        self.edit_profile(slug, window, cx, |stored, library| {
            select_version(&mut stored.profile, library, &key.id, &key.version);
            let outcome = enable_mod(&mut stored.profile, library, &key.id);
            let mut message = format!("'{}' adicionado a '{}'.", key.id, stored.profile.name);
            if !outcome.missing_dependencies.is_empty() {
                message.push_str(&format!(
                    " Falta instalar: {}.",
                    outcome.missing_dependencies.join(", ")
                ));
            }
            Some(message)
        });
    }

    fn render_modal(&self, modal: &Modal, cx: &mut Context<Self>) -> AnyElement {
        let mut width = MODAL_WIDTH;
        let mut body = div().flex().flex_col().gap(px(SPACE_2));
        let (title, confirm_label, destructive) = match modal {
            Modal::CreateProfile => ("Novo perfil", Some("Criar"), false),
            Modal::RenameProfile { .. } => ("Renomear perfil", Some("Renomear"), false),
            Modal::DuplicateProfile { .. } => ("Duplicar perfil", Some("Duplicar"), false),
            Modal::DeleteProfile { .. } => ("Excluir perfil", Some("Excluir"), true),
            Modal::MoveWorlds { .. } => ("Mover os mundos?", Some("Mover"), false),
            Modal::NewWorld { play_after, .. } => (
                "Novo mundo",
                Some(if *play_after {
                    "Criar e jogar"
                } else {
                    "Criar"
                }),
                false,
            ),
            Modal::DeleteWorld { .. } => ("Apagar mundo", Some("Apagar"), true),
            Modal::ConfirmWorldMods { .. } => (
                "Os mods deste mundo mudaram",
                Some("Jogar mesmo assim"),
                false,
            ),
            Modal::ReplaceMod { .. } => ("Substituir mod", Some("Substituir"), true),
            Modal::RemoveMod { .. } => ("Remover mod", Some("Remover"), true),
            Modal::AddToProfile { .. } => ("Adicionar a um perfil", None, false),
            Modal::GameFailure { .. } => ("O jogo encerrou com erro", None, false),
        };
        match modal {
            Modal::CreateProfile | Modal::RenameProfile { .. } | Modal::DuplicateProfile { .. } => {
                body = body.child(
                    div()
                        .h(px(CONTROL_HEIGHT))
                        .bg(studio_field())
                        .rounded(px(RADIUS_CONTROL))
                        .child(Input::new(&self.name_input)),
                );
            }
            Modal::DeleteProfile {
                name,
                worlds,
                chosen_directory,
                ..
            } => {
                body = body.child(delete_profile_message(
                    name,
                    *worlds,
                    chosen_directory.as_deref(),
                ));
            }
            Modal::MoveWorlds {
                current,
                destination,
                worlds,
                shared_with,
                ..
            } => {
                body = body
                    .child(format!(
                        "A pasta atual tem {}. Mover para a nova pasta?",
                        counted(*worlds, "mundo", "mundos")
                    ))
                    .child(render_note(
                        format!("Atual: {}", current.display()),
                        studio_muted(),
                    ))
                    .child(render_note(
                        format!("Nova: {}", destination.display()),
                        studio_muted(),
                    ));
                if !shared_with.is_empty() {
                    body = body.child(render_note(
                        format!(
                            "Esta pasta também é usada por: {}. Se mover, esses perfis deixam de ver os mundos.",
                            shared_with.join(", ")
                        ),
                        studio_danger(),
                    ));
                }
            }
            Modal::NewWorld { .. } => {
                for input in [&self.world_name_input, &self.seed_input] {
                    body = body.child(
                        div()
                            .h(px(CONTROL_HEIGHT))
                            .bg(studio_field())
                            .rounded(px(RADIUS_CONTROL))
                            .child(Input::new(input)),
                    );
                }
                body = body.child(render_note(
                    "Semente: um número é usado direto, um texto vira número e vazio sorteia.",
                    studio_muted(),
                ));
            }
            Modal::DeleteWorld { name, .. } => {
                body = body.child(delete_world_message(name));
            }
            Modal::ConfirmWorldMods { lines, .. } => {
                for line in lines {
                    body = body.child(render_note(line.clone(), studio_danger()));
                }
                body = body.child(
                    "Partes de mods ausentes ficam guardadas; terreno não alterado pode mudar.",
                );
            }
            Modal::ReplaceMod { key, .. } => {
                body = body.child(format!(
                    "{} {} já está instalado com conteúdo diferente. Substituir o arquivo?",
                    key.id, key.version
                ));
            }
            Modal::RemoveMod {
                installed,
                profiles,
            } => {
                body = body.child(format!(
                    "Remover {} {} da biblioteca?",
                    installed.key.id, installed.key.version
                ));
                if !profiles.is_empty() {
                    body = body.child(render_note(
                        format!(
                            "Esta versão é usada em: {}. Esses perfis não montam até você escolher outra.",
                            profiles.join(", ")
                        ),
                        studio_danger(),
                    ));
                }
            }
            Modal::AddToProfile { key } => {
                for (index, stored) in self.store.profiles().iter().enumerate() {
                    let slug = stored.slug.clone();
                    let key = key.clone();
                    body = body.child(
                        Button::new(("add-to-profile", index))
                            .label(stored.profile.name.clone())
                            .h(px(CONTROL_HEIGHT))
                            .w_full()
                            .disabled(self.is_profile_locked(&stored.slug))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add_to_profile(&slug, &key, window, cx);
                            })),
                    );
                }
            }
            Modal::GameFailure { code, log_tail } => {
                width = FAILURE_MODAL_WIDTH;
                body = body.child(format!("Código de saída: {code}"));
                let mut log = div()
                    .id("game-log")
                    .flex()
                    .flex_col()
                    .max_h(px(LOG_HEIGHT))
                    .overflow_y_scroll()
                    .p(px(SPACE_2))
                    .rounded(px(RADIUS_CONTROL))
                    .bg(studio_field())
                    .font_family(MONOSPACE_FONT)
                    .text_size(px(TEXT_SMALL));
                if log_tail.is_empty() {
                    log = log.child(
                        div()
                            .text_color(studio_muted())
                            .child("Sem log desta execução."),
                    );
                }
                for line in log_tail {
                    log = log.child(div().child(line.clone()));
                }
                body = body.child(log);
            }
        }

        let mut footer = div()
            .flex()
            .flex_row()
            .justify_end()
            .gap(px(SPACE_2))
            .child(
                Button::new("modal-cancel")
                    .ghost()
                    .label(if confirm_label.is_some() {
                        "Cancelar"
                    } else {
                        "Fechar"
                    })
                    .h(px(CONTROL_HEIGHT))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_modal(window, cx);
                        cx.notify();
                    })),
            );
        if let Modal::MoveWorlds {
            slug,
            saves_directory,
            ..
        } = modal
        {
            let slug = slug.clone();
            let saves_directory = saves_directory.clone();
            footer = footer.child(
                Button::new("modal-keep-worlds")
                    .label("Deixar onde estão")
                    .h(px(CONTROL_HEIGHT))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_modal(window, cx);
                        this.keep_worlds(&slug, saves_directory.clone(), window, cx);
                    })),
            );
        }
        if let Some(label) = confirm_label {
            let mut confirm = Button::new("modal-confirm")
                .label(label)
                .h(px(CONTROL_HEIGHT))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.confirm_modal(window, cx);
                }));
            if destructive {
                confirm = confirm.text_color(studio_danger());
            }
            footer = footer.child(confirm);
        }

        div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(studio_bg().opacity(BACKDROP_OPACITY))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_4))
                    .w(px(width))
                    .p(px(SPACE_4))
                    .rounded(px(RADIUS_PANEL))
                    .bg(studio_surface())
                    .border_1()
                    .border_color(studio_border())
                    .shadow_md()
                    .child(render_section_title(title))
                    .child(body)
                    .child(footer),
            )
            .into_any_element()
    }

    fn render_profile_menu(&self, menu: &ProfileMenu, cx: &mut Context<Self>) -> AnyElement {
        let readable = self.store.find(&menu.slug);
        let name = readable
            .map(|stored| stored.profile.name.clone())
            .unwrap_or_else(|| menu.slug.clone());
        let locked = self.is_profile_locked(&menu.slug);
        let in_use = locked || self.is_building(&menu.slug);
        let rename_slug = menu.slug.clone();
        let rename_name = name.clone();
        let duplicate_slug = menu.slug.clone();
        let duplicate_name = format!("{name} (cópia)");
        let delete_slug = menu.slug.clone();

        let popup = div()
            .absolute()
            .left(menu.position.x)
            .top(menu.position.y)
            .w(px(MENU_WIDTH))
            .p(px(SPACE_1))
            .rounded(px(RADIUS_PANEL))
            .bg(studio_surface())
            .border_1()
            .border_color(studio_border())
            .shadow_md()
            .flex()
            .flex_col()
            .gap(px(SPACE_1))
            .occlude()
            .child(
                Button::new("profile-menu-rename")
                    .ghost()
                    .label("Renomear")
                    .disabled(readable.is_none() || locked)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let modal = Modal::RenameProfile {
                            slug: rename_slug.clone(),
                        };
                        this.open_name_modal(modal, rename_name.clone(), window, cx);
                    })),
            )
            .child(
                Button::new("profile-menu-duplicate")
                    .ghost()
                    .label("Duplicar")
                    .disabled(readable.is_none())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let modal = Modal::DuplicateProfile {
                            slug: duplicate_slug.clone(),
                        };
                        this.open_name_modal(modal, duplicate_name.clone(), window, cx);
                    })),
            )
            .child(
                Button::new("profile-menu-delete")
                    .ghost()
                    .label("Excluir")
                    .text_color(studio_danger())
                    .disabled(in_use)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.profile_menu = None;
                        let profile_folder =
                            WorldLocation::profile_default(&this.paths, &delete_slug);
                        let worlds =
                            WorldStore::load(&profile_folder).map_or(0, |store| store.len());
                        let chosen_directory = this
                            .store
                            .find(&delete_slug)
                            .and_then(|stored| stored.profile.saves_directory.clone());
                        this.modal = Some(Modal::DeleteProfile {
                            slug: delete_slug.clone(),
                            name: name.clone(),
                            worlds,
                            chosen_directory,
                        });
                        cx.notify();
                    })),
            );

        div()
            .id("profile-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.profile_menu = None;
                    cx.notify();
                }),
            )
            .child(popup)
            .into_any_element()
    }
}

fn render_limits_popover(
    text: String,
    position: Point<Pixels>,
    cx: &mut Context<LauncherApp>,
) -> AnyElement {
    div()
        .id("limits-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.settings.limits_popover = None;
                cx.notify();
            }),
        )
        .child(
            div()
                .absolute()
                .left(position.x)
                .top(position.y)
                .p(px(SPACE_2))
                .rounded(px(RADIUS_PANEL))
                .bg(studio_surface())
                .border_1()
                .border_color(studio_border())
                .shadow_md()
                .text_size(px(TEXT_SMALL))
                .child(text),
        )
        .into_any_element()
}
