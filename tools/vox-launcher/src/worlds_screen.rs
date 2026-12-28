use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::*;
use vox_desktop_ui::theme::{
    CONTROL_HEIGHT, RADIUS_PANEL, SPACE_1, SPACE_2, SPACE_3, studio_accent, studio_border,
    studio_danger, studio_muted, studio_selection_bg, studio_surface,
};
use vox_launcher_core::{
    InstalledMod, ModDifference, ModDifferenceKind, MovedWorld, StoredWorld, SystemTrash,
    WorldLocation, WorldStore, compare_mods, move_worlds, resolve_load_order,
    resolve_saves_directory,
};

use crate::app::{
    LauncherApp, MONOSPACE_FONT, TEXT_SMALL, counted, render_note, render_section_title,
};
use crate::dialogs::Modal;

const MENU_WIDTH: f32 = 160.0;
const SECONDS_PER_MINUTE: u64 = 60;
const MINUTES_PER_HOUR: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CivilTime {
    pub(crate) year: u16,
    pub(crate) month: u16,
    pub(crate) day: u16,
    pub(crate) hour: u16,
    pub(crate) minute: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorldWarning {
    pub(crate) text: String,
    pub(crate) is_problem: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorldRow {
    pub(crate) folder: String,
    pub(crate) name: String,
    pub(crate) details: String,
    pub(crate) warnings: Vec<WorldWarning>,
    pub(crate) readable: bool,
    pub(crate) open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlayDecision {
    CreateWorld,
    AlreadyOpen { name: String },
    ConfirmMods { folder: String, lines: Vec<String> },
    Start { folder: String },
}

pub(crate) struct WorldMenu {
    pub(crate) folder: String,
    pub(crate) position: Point<Pixels>,
}

impl LauncherApp {
    pub(crate) fn refresh_worlds(&mut self) {
        self.worlds = None;
        self.world_rows = Vec::new();
        self.world_menu = None;
        let Some(slug) = self.selected_profile.clone() else {
            return;
        };
        let Some(location) = self.world_location(&slug) else {
            return;
        };
        match WorldStore::load(&location) {
            Ok(store) => {
                let mods = self.profile_load_order(&slug);
                self.world_rows = world_rows(&store, mods.as_deref(), local_time);
                if let Some(running) = self.running_world(&slug) {
                    for row in &mut self.world_rows {
                        row.open |= row.folder == running;
                    }
                }
                self.worlds = Some(store);
            }
            Err(error) => self.report_error(error.to_string()),
        }
    }

    pub(crate) fn world_location(&self, slug: &str) -> Option<WorldLocation> {
        self.store
            .find(slug)
            .map(|stored| WorldLocation::new(&self.paths, stored))
    }

    pub(crate) fn keep_worlds(
        &mut self,
        slug: &str,
        saves_directory: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.world_location(slug) else {
            return;
        };
        let message = format!(
            "Pasta alterada. Os mundos continuam em '{}'.",
            current.directory().display()
        );
        self.edit_profile(slug, window, cx, |stored, _| {
            stored.profile.saves_directory = saves_directory;
            Some(message)
        });
    }

    pub(crate) fn start_moving_worlds(
        &mut self,
        slug: String,
        saves_directory: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = self.folder_change_block(&slug) {
            self.report_error(reason);
            return;
        }
        let Some(location) = self.world_location(&slug) else {
            return;
        };
        let destination = saves_directory
            .clone()
            .unwrap_or_else(|| self.paths.profile_saves_directory(&slug));
        self.moving_worlds = Some(slug.clone());
        self.report_info("Movendo os mundos…");
        let task = cx.background_executor().spawn(async move {
            move_worlds(&location, &destination).map_err(|error| error.to_string())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_moving_worlds(&slug, saves_directory, result, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn selected_world(&self) -> Option<String> {
        let remembered = self
            .selected_profile
            .as_ref()
            .and_then(|slug| self.preferences.last_worlds.get(slug));
        selected_folder(&self.world_rows, remembered.map(String::as_str))
    }

    pub(crate) fn select_world(&mut self, slug: &str, folder: &str) {
        remember_world(&mut self.preferences.last_worlds, slug, folder);
        self.save_preferences();
    }

    pub(crate) fn profile_load_order(&self, slug: &str) -> Option<Vec<InstalledMod>> {
        let stored = self.store.find(slug)?;
        resolve_load_order(&stored.profile, &self.library).ok()
    }

    pub(crate) fn play_decision_of(&self, slug: &str) -> Option<PlayDecision> {
        let store = self.worlds.as_ref().filter(|store| store.slug() == slug)?;
        let mods = self.profile_load_order(slug)?;
        let selected = self.selected_world();
        let world = selected.as_deref().and_then(|folder| store.find(folder));
        let open = world.is_some_and(|world| {
            store.is_open(&world.folder)
                || self.running_world(slug).as_deref() == Some(world.folder.as_str())
        });
        Some(play_decision(world, open, &mods))
    }

    pub(crate) fn open_new_world(
        &mut self,
        play_after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(slug) = self.selected_profile.clone() else {
            return;
        };
        for input in [&self.world_name_input, &self.seed_input] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.world_name_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        self.profile_menu = None;
        self.world_menu = None;
        self.modal = Some(Modal::NewWorld { slug, play_after });
        cx.notify();
    }

    pub(crate) fn create_world(
        &mut self,
        slug: String,
        play_after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.world_name_input.read(cx).value().to_string();
        let seed = self.seed_input.read(cx).value().to_string();
        let Some(mods) = self.profile_load_order(&slug) else {
            self.report_error("Resolva os problemas do perfil antes de criar um mundo.");
            return;
        };
        if let Some(reason) = self.moving_worlds_block() {
            self.report_error(reason);
            return;
        }
        let Some(location) = self.world_location(&slug) else {
            return;
        };
        let created =
            WorldStore::load(&location).and_then(|mut store| store.create(&name, &seed, &mods));
        match created {
            Ok(folder) => {
                self.select_world(&slug, &folder);
                self.refresh_worlds();
                self.report_info(format!("Mundo '{}' criado.", name.trim()));
                if play_after {
                    self.launch_world(slug, folder, window, cx);
                }
            }
            Err(error) => {
                self.report_error(error.to_string());
                self.modal = Some(Modal::NewWorld { slug, play_after });
            }
        }
    }

    pub(crate) fn delete_world(&mut self, slug: &str, folder: &str) {
        if self.running_world(slug).as_deref() == Some(folder) {
            self.report_error("Feche o jogo para apagar este mundo.");
            return;
        }
        if let Some(reason) = self.moving_worlds_block() {
            self.report_error(reason);
            return;
        }
        let Some(location) = self.world_location(slug) else {
            return;
        };
        let result =
            WorldStore::load(&location).and_then(|mut store| store.delete(folder, &SystemTrash));
        match result {
            Ok(()) => {
                self.preferences
                    .last_worlds
                    .retain(|profile, world| profile != slug || world != folder);
                self.save_preferences();
                self.report_info("Mundo enviado à Lixeira.");
            }
            Err(error) => self.report_error(error.to_string()),
        }
        self.refresh_worlds();
    }

    pub(crate) fn render_new_world_button(&self, slug: &str, cx: &mut Context<Self>) -> Button {
        Button::new("new-world")
            .label("Novo mundo…")
            .h(px(CONTROL_HEIGHT))
            .disabled(
                self.moving_worlds.is_some()
                    || self.profile_load_order(slug).is_none()
                    || self
                        .world_location(slug)
                        .is_some_and(|location| location.is_missing()),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_new_world(false, window, cx);
            }))
    }

    pub(crate) fn render_profile_worlds(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .child(self.render_saves_directory(cx));
        if self
            .selected_profile
            .as_deref()
            .and_then(|slug| self.world_location(slug))
            .is_some_and(|location| location.is_missing())
        {
            return list.into_any_element();
        }
        if self.world_rows.is_empty() {
            return list
                .child(render_note(
                    "Nenhum mundo. Use Novo mundo… ou Jogar para criar o primeiro.",
                    studio_muted(),
                ))
                .into_any_element();
        }
        list = list.child(render_note(
            "Clique com o botão direito em um mundo para apagá-lo.",
            studio_muted(),
        ));
        let selected = self.selected_world();
        for (index, row) in self.world_rows.iter().enumerate() {
            let is_selected = selected.as_deref() == Some(row.folder.as_str());
            list = list.child(render_world_row(index, row, is_selected, cx));
        }
        list.into_any_element()
    }

    pub(crate) fn render_world_menu(&self, menu: &WorldMenu, cx: &mut Context<Self>) -> AnyElement {
        let row = self.world_rows.iter().find(|row| row.folder == menu.folder);
        let open = row.is_some_and(|row| row.open);
        let name = row
            .filter(|row| row.readable)
            .map_or_else(|| menu.folder.clone(), |row| row.name.clone());
        let folder = menu.folder.clone();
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
            .occlude()
            .child(
                Button::new("world-menu-delete")
                    .ghost()
                    .label("Apagar")
                    .text_color(if open {
                        studio_muted()
                    } else {
                        studio_danger()
                    })
                    .disabled(open || self.moving_worlds.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.world_menu = None;
                        if let Some(slug) = this.selected_profile.clone() {
                            this.modal = Some(Modal::DeleteWorld {
                                slug,
                                folder: folder.clone(),
                                name: name.clone(),
                            });
                        }
                        cx.notify();
                    })),
            );
        div()
            .id("world-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.world_menu = None;
                    cx.notify();
                }),
            )
            .child(popup)
            .into_any_element()
    }

    fn moving_worlds_block(&self) -> Option<&'static str> {
        self.moving_worlds
            .is_some()
            .then_some("Aguarde a mudança dos mundos terminar.")
    }

    fn folder_change_block(&self, slug: &str) -> Option<&'static str> {
        self.lock_reason(slug).or_else(|| {
            self.building
                .is_some()
                .then_some("Aguarde a montagem do pacote terminar.")
        })
    }

    fn profiles_sharing_folder(&self, slug: &str) -> Vec<String> {
        let Some(directory) = self
            .store
            .find(slug)
            .and_then(|stored| stored.profile.saves_directory.as_ref())
        else {
            return Vec::new();
        };
        self.store
            .profiles()
            .iter()
            .filter(|other| other.slug != slug)
            .filter(|other| other.profile.saves_directory.as_ref() == Some(directory))
            .map(|other| other.profile.name.clone())
            .collect()
    }

    fn choose_saves_directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.selected_profile.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            if let Some(handle) = rfd::AsyncFileDialog::new().pick_folder().await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.request_saves_directory(&slug, handle.path(), window, cx);
                });
            }
        })
        .detach();
    }

    fn request_saves_directory(
        &mut self,
        slug: &str,
        chosen: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = self.folder_change_block(slug) {
            self.report_error(reason);
            cx.notify();
            return;
        }
        let saves_directory = match resolve_saves_directory(&self.paths, slug, chosen) {
            Ok(saves_directory) => saves_directory,
            Err(error) => {
                self.report_error(error.to_string());
                cx.notify();
                return;
            }
        };
        let Some(stored) = self.store.find(slug) else {
            return;
        };
        if stored.profile.saves_directory == saves_directory {
            return;
        }
        let location = WorldLocation::new(&self.paths, stored);
        let worlds = WorldStore::load(&location).map_or(0, |store| store.len());
        if worlds == 0 {
            self.edit_profile(slug, window, cx, |stored, _| {
                stored.profile.saves_directory = saves_directory;
                Some("Pasta dos mundos alterada.".to_string())
            });
            return;
        }
        self.profile_menu = None;
        self.world_menu = None;
        self.modal = Some(Modal::MoveWorlds {
            slug: slug.to_string(),
            destination: saves_directory
                .clone()
                .unwrap_or_else(|| self.paths.profile_saves_directory(slug)),
            saves_directory,
            current: location.directory().to_path_buf(),
            worlds,
            shared_with: self.profiles_sharing_folder(slug),
        });
        cx.notify();
    }

    fn finish_moving_worlds(
        &mut self,
        slug: &str,
        saves_directory: Option<PathBuf>,
        result: Result<Vec<MovedWorld>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.moving_worlds = None;
        match result {
            Ok(moved) => {
                if let Some(remembered) = self.preferences.last_worlds.get_mut(slug)
                    && let Some(world) = moved.iter().find(|world| world.old_folder == *remembered)
                {
                    remembered.clone_from(&world.new_folder);
                    self.save_preferences();
                }
                if let Some(mut stored) = self.store.find(slug).cloned() {
                    stored.profile.saves_directory = saves_directory;
                    let destination = WorldLocation::new(&self.paths, &stored);
                    match self.store.save(&self.paths, &stored) {
                        Ok(()) => self.report_info(format!(
                            "Mundos movidos para '{}'.",
                            destination.directory().display()
                        )),
                        Err(error) => self.report_error(format!(
                            "Os mundos foram movidos para '{}', mas o perfil não foi salvo: {error}",
                            destination.directory().display()
                        )),
                    }
                }
            }
            Err(error) => self.report_error(error),
        }
        self.refresh_profile(window, cx);
        cx.notify();
    }

    fn render_saves_directory(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((slug, location)) = self
            .selected_profile
            .as_deref()
            .and_then(|slug| Some((slug, self.world_location(slug)?)))
        else {
            return div().into_any_element();
        };
        let blocked = self.folder_change_block(slug).is_some();
        let mut actions = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(SPACE_2))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(MONOSPACE_FONT)
                    .text_size(px(TEXT_SMALL))
                    .child(location.directory().display().to_string()),
            )
            .child(
                Button::new("change-saves-directory")
                    .label("Alterar…")
                    .h(px(CONTROL_HEIGHT))
                    .disabled(blocked)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_saves_directory(window, cx);
                    })),
            );
        if location.is_custom() {
            actions = actions.child(
                Button::new("reset-saves-directory")
                    .label("Usar a pasta do perfil")
                    .h(px(CONTROL_HEIGHT))
                    .disabled(blocked)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(slug) = this.selected_profile.clone() {
                            let folder = this.paths.profile_saves_directory(&slug);
                            this.request_saves_directory(&slug, &folder, window, cx);
                        }
                    })),
            );
        }
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_1))
            .pb(px(SPACE_2))
            .border_b_1()
            .border_color(studio_border())
            .child(render_section_title("Pasta dos mundos"))
            .child(actions);
        if location.is_missing() {
            section = section.child(render_note(
                "A pasta escolhida não foi encontrada. Reconecte o disco ou escolha outra pasta.",
                studio_danger(),
            ));
        }
        let shared_with = self.profiles_sharing_folder(slug);
        if !shared_with.is_empty() {
            section = section.child(render_note(
                format!(
                    "Pasta também usada por: {}. Os mundos são compartilhados.",
                    shared_with.join(", ")
                ),
                studio_accent(),
            ));
        }
        section.into_any_element()
    }

    fn running_world(&self, slug: &str) -> Option<String> {
        self.session
            .as_ref()
            .filter(|session| session.slug() == slug)
            .and_then(|session| session.world().map(str::to_string))
    }
}

pub(crate) fn delete_profile_message(
    name: &str,
    worlds: usize,
    chosen_directory: Option<&Path>,
) -> String {
    let worlds = match (worlds, chosen_directory) {
        (0, None) => "Ele não tem mundos.".to_string(),
        (0, Some(_)) => String::new(),
        (1, _) => "1 mundo da pasta do perfil será apagado junto.".to_string(),
        (count, _) => format!(
            "{} da pasta do perfil serão apagados junto.",
            counted(count, "mundo", "mundos")
        ),
    };
    let kept = chosen_directory.map_or_else(String::new, |directory| {
        format!(" Os mundos em '{}' não são apagados.", directory.display())
    });
    let separator = if worlds.is_empty() { "" } else { " " };
    format!(
        "Excluir o perfil '{name}', com suas configurações e seu pacote?{separator}{worlds}{kept} A pasta do perfil vai para a Lixeira do Windows."
    )
}

pub(crate) fn delete_world_message(name: &str) -> String {
    format!("Apagar o mundo '{name}'? A pasta vai para a Lixeira do Windows.")
}

fn render_world_row(
    index: usize,
    row: &WorldRow,
    selected: bool,
    cx: &mut Context<LauncherApp>,
) -> AnyElement {
    let mut title = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_2))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.name.clone()),
        );
    if row.open {
        title = title.child(
            div()
                .text_size(px(TEXT_SMALL))
                .text_color(studio_muted())
                .child("aberto"),
        );
    }
    let mut card = div()
        .id(("profile-world", index))
        .flex()
        .flex_col()
        .gap(px(SPACE_1))
        .px(px(SPACE_3))
        .py(px(SPACE_2))
        .rounded(px(RADIUS_PANEL))
        .border_1()
        .border_color(if selected {
            studio_accent()
        } else {
            studio_border()
        })
        .child(title);
    card = if selected {
        card.bg(studio_selection_bg())
    } else {
        card.hover(|style| style.bg(studio_surface()))
    };
    if !row.details.is_empty() {
        card = card.child(
            div()
                .text_size(px(TEXT_SMALL))
                .text_color(studio_muted())
                .child(row.details.clone()),
        );
    }
    for warning in &row.warnings {
        let color = if warning.is_problem {
            studio_danger()
        } else {
            studio_muted()
        };
        card = card.child(render_note(warning.text.clone(), color));
    }
    if row.readable {
        let folder = row.folder.clone();
        card = card
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(slug) = this.selected_profile.clone() {
                    this.select_world(&slug, &folder);
                }
                cx.notify();
            }));
    }
    let folder = row.folder.clone();
    card.on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            this.world_menu = Some(WorldMenu {
                folder: folder.clone(),
                position: event.position,
            });
            cx.notify();
        }),
    )
    .into_any_element()
}

fn world_rows(
    store: &WorldStore,
    mods: Option<&[InstalledMod]>,
    local_time: impl Fn(u64) -> Option<CivilTime>,
) -> Vec<WorldRow> {
    let readable = store.worlds().iter().map(|world| {
        let differences = mods.map_or_else(Vec::new, |mods| compare_mods(&world.manifest, mods));
        let last_played = match world.manifest.last_saved_at {
            Some(saved_at) => match local_time(saved_at) {
                Some(time) => format!("Jogado em {}", format_date(time)),
                None => "Data desconhecida".to_string(),
            },
            None => "Nunca jogado".to_string(),
        };
        WorldRow {
            folder: world.folder.clone(),
            name: world.manifest.name.clone(),
            details: format!(
                "{last_played} · {} · Semente {}",
                format_play_time(world.manifest.played_seconds),
                world.manifest.seed
            ),
            warnings: differences
                .iter()
                .map(|difference| WorldWarning {
                    text: difference_text(difference),
                    is_problem: needs_confirmation(difference),
                })
                .collect(),
            readable: true,
            open: store.is_open(&world.folder),
        }
    });
    let unreadable = store.unreadable().iter().map(|world| WorldRow {
        folder: world.folder.clone(),
        name: format!("{} · ilegível", world.folder),
        details: String::new(),
        warnings: vec![WorldWarning {
            text: world.reason.clone(),
            is_problem: true,
        }],
        readable: false,
        open: store.is_open(&world.folder),
    });
    readable.chain(unreadable).collect()
}

fn selected_folder(rows: &[WorldRow], remembered: Option<&str>) -> Option<String> {
    let mut readable = rows.iter().filter(|row| row.readable);
    remembered
        .and_then(|folder| rows.iter().find(|row| row.readable && row.folder == folder))
        .or_else(|| readable.next())
        .map(|row| row.folder.clone())
}

fn remember_world(last_worlds: &mut BTreeMap<String, String>, slug: &str, folder: &str) {
    last_worlds.insert(slug.to_string(), folder.to_string());
}

fn play_decision(world: Option<&StoredWorld>, open: bool, mods: &[InstalledMod]) -> PlayDecision {
    let Some(world) = world else {
        return PlayDecision::CreateWorld;
    };
    if open {
        return PlayDecision::AlreadyOpen {
            name: world.manifest.name.clone(),
        };
    }
    let lines: Vec<String> = compare_mods(&world.manifest, mods)
        .iter()
        .filter(|difference| needs_confirmation(difference))
        .map(difference_text)
        .collect();
    let folder = world.folder.clone();
    if lines.is_empty() {
        PlayDecision::Start { folder }
    } else {
        PlayDecision::ConfirmMods { folder, lines }
    }
}

fn needs_confirmation(difference: &ModDifference) -> bool {
    !matches!(difference.kind, ModDifferenceKind::Added { .. })
}

fn difference_text(difference: &ModDifference) -> String {
    let id = &difference.id;
    match &difference.kind {
        ModDifferenceKind::Missing { saved_version } => {
            format!("Mod ausente: {id} {saved_version}")
        }
        ModDifferenceKind::VersionChanged { saved, current } => {
            format!("Mod com outra versão: {id} ({saved} → {current})")
        }
        ModDifferenceKind::ContentChanged { version } => {
            format!("Mod com conteúdo diferente: {id} {version}")
        }
        ModDifferenceKind::Added { version } => format!("Mod novo: {id} {version}"),
    }
}

fn format_date(time: CivilTime) -> String {
    format!(
        "{:02}/{:02}/{:04} {:02}:{:02}",
        time.day, time.month, time.year, time.hour, time.minute
    )
}

fn format_play_time(seconds: u64) -> String {
    let minutes = seconds / SECONDS_PER_MINUTE;
    let hours = minutes / MINUTES_PER_HOUR;
    let remaining = minutes % MINUTES_PER_HOUR;
    match (seconds, hours) {
        (0, _) => "sem tempo de jogo".to_string(),
        _ if minutes == 0 => "menos de 1 min de jogo".to_string(),
        (_, 0) => format!("{minutes} min de jogo"),
        _ => format!("{hours} h {remaining:02} min de jogo"),
    }
}

#[cfg(windows)]
fn local_time(unix_seconds: u64) -> Option<CivilTime> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

    const UNIX_EPOCH_IN_FILE_TIME_SECONDS: u64 = 11_644_473_600;
    const FILE_TIME_TICKS_PER_SECOND: u64 = 10_000_000;

    let ticks = unix_seconds
        .checked_add(UNIX_EPOCH_IN_FILE_TIME_SECONDS)?
        .checked_mul(FILE_TIME_TICKS_PER_SECOND)?;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut universal = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    unsafe {
        FileTimeToSystemTime(&file_time, &mut universal).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &universal, &mut local).ok()?;
    }
    Some(CivilTime {
        year: local.wYear,
        month: local.wMonth,
        day: local.wDay,
        hour: local.wHour,
        minute: local.wMinute,
    })
}

#[cfg(unix)]
fn local_time(unix_seconds: u64) -> Option<CivilTime> {
    #[repr(C)]
    struct CalendarTime {
        second: i32,
        minute: i32,
        hour: i32,
        day_of_month: i32,
        month: i32,
        years_since_1900: i32,
        day_of_week: i32,
        day_of_year: i32,
        daylight_saving: i32,
        offset_seconds: std::ffi::c_long,
        zone_name: *const std::ffi::c_char,
    }

    unsafe extern "C" {
        fn localtime_r(
            seconds: *const std::ffi::c_long,
            result: *mut CalendarTime,
        ) -> *mut CalendarTime;
    }

    let seconds = std::ffi::c_long::try_from(unix_seconds).ok()?;
    let mut calendar = CalendarTime {
        second: 0,
        minute: 0,
        hour: 0,
        day_of_month: 0,
        month: 0,
        years_since_1900: 0,
        day_of_week: 0,
        day_of_year: 0,
        daylight_saving: 0,
        offset_seconds: 0,
        zone_name: std::ptr::null(),
    };
    if unsafe { localtime_r(&seconds, &mut calendar) }.is_null() {
        return None;
    }
    Some(CivilTime {
        year: (calendar.years_since_1900 + 1900) as u16,
        month: (calendar.month + 1) as u16,
        day: calendar.day_of_month as u16,
        hour: calendar.hour as u16,
        minute: calendar.minute as u16,
    })
}

#[cfg(not(any(windows, unix)))]
fn local_time(_unix_seconds: u64) -> Option<CivilTime> {
    None
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};

    use vox_launcher_core::{
        InstalledMod, LauncherPaths, ModVersionKey, SavedMod, StoredWorld, WorldLocation,
        WorldManifest, WorldStore,
    };

    use super::{
        CivilTime, PlayDecision, WorldRow, delete_profile_message, delete_world_message,
        format_date, format_play_time, play_decision, remember_world, selected_folder, world_rows,
    };

    struct TemporaryRoot(PathBuf);

    impl TemporaryRoot {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("vox-worlds-screen-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("criar pasta temporária");
            Self(path)
        }
    }

    impl Drop for TemporaryRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn installed(id: &str, version: &str) -> InstalledMod {
        InstalledMod {
            key: ModVersionKey {
                id: id.to_string(),
                version: version.to_string(),
            },
            name: id.to_string(),
            dependencies: Vec::new(),
            path: PathBuf::new(),
            file_size: 0,
            payload_checksum: 1,
        }
    }

    fn world(folder: &str, mods: &[(&str, &str)]) -> StoredWorld {
        let mut manifest = WorldManifest::new(folder, 9, 1);
        manifest.mods = mods
            .iter()
            .map(|(id, version)| SavedMod {
                id: id.to_string(),
                version: version.to_string(),
                payload_crc32: 1,
            })
            .collect();
        StoredWorld {
            folder: folder.to_string(),
            manifest,
        }
    }

    fn row(folder: &str, readable: bool) -> WorldRow {
        WorldRow {
            folder: folder.to_string(),
            name: folder.to_string(),
            details: String::new(),
            warnings: Vec::new(),
            readable,
            open: false,
        }
    }

    #[test]
    fn launcher_worlds_screen_rows_describe_each_world() {
        let root = TemporaryRoot::new("rows");
        let paths = LauncherPaths::new(root.0.clone());
        let location = WorldLocation::profile_default(&paths, "teste");
        let mut store = WorldStore::load(&location).expect("listar");
        store
            .create("Ilha", "48213", &[installed("core", "1.0.0")])
            .expect("criar");
        fs::create_dir_all(location.world_directory("quebrado")).expect("criar pasta");
        let store = WorldStore::load(&location).expect("listar");
        let rows = world_rows(&store, Some(&[installed("novo", "2.0.0")]), |_| None);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Ilha");
        assert_eq!(
            rows[0].details,
            "Nunca jogado · sem tempo de jogo · Semente 48213"
        );
        assert_eq!(rows[0].warnings[0].text, "Mod ausente: core 1.0.0");
        assert!(rows[0].warnings[0].is_problem);
        assert_eq!(rows[0].warnings[1].text, "Mod novo: novo 2.0.0");
        assert!(!rows[0].warnings[1].is_problem);
        assert_eq!(rows[1].name, "quebrado · ilegível");
        assert!(!rows[1].readable);
        assert!(!rows[1].warnings[0].text.is_empty());
    }

    #[test]
    fn launcher_worlds_screen_selection_skips_unreadable_worlds() {
        let rows = [row("a", true), row("b", true), row("c", false)];
        assert_eq!(selected_folder(&rows, Some("b")).as_deref(), Some("b"));
        assert_eq!(selected_folder(&rows, Some("c")).as_deref(), Some("a"));
        assert_eq!(selected_folder(&rows, Some("sumiu")).as_deref(), Some("a"));
        assert_eq!(selected_folder(&rows, None).as_deref(), Some("a"));
        assert_eq!(selected_folder(&rows[2..], Some("c")), None);
        let mut last_worlds = BTreeMap::new();
        remember_world(&mut last_worlds, "perfil", "b");
        assert_eq!(last_worlds["perfil"], "b");
    }

    #[test]
    fn launcher_worlds_screen_play_decision() {
        let mods = [installed("core", "1.0.0"), installed("novo", "1.0.0")];
        assert_eq!(play_decision(None, false, &mods), PlayDecision::CreateWorld);
        let same = world("ilha", &[("core", "1.0.0")]);
        assert_eq!(
            play_decision(Some(&same), false, &mods),
            PlayDecision::Start {
                folder: "ilha".to_string()
            }
        );
        assert_eq!(
            play_decision(Some(&same), true, &mods),
            PlayDecision::AlreadyOpen {
                name: "ilha".to_string()
            }
        );
        let changed = world("velho", &[("core", "0.9.0"), ("maquinas", "1.0.0")]);
        assert_eq!(
            play_decision(Some(&changed), false, &mods),
            PlayDecision::ConfirmMods {
                folder: "velho".to_string(),
                lines: vec![
                    "Mod com outra versão: core (0.9.0 → 1.0.0)".to_string(),
                    "Mod ausente: maquinas 1.0.0".to_string(),
                ]
            }
        );
    }

    #[test]
    fn launcher_worlds_screen_texts() {
        assert_eq!(format_play_time(0), "sem tempo de jogo");
        assert_eq!(format_play_time(59), "menos de 1 min de jogo");
        assert_eq!(format_play_time(600), "10 min de jogo");
        assert_eq!(format_play_time(4200), "1 h 10 min de jogo");
        let time = CivilTime {
            year: 2026,
            month: 12,
            day: 6,
            hour: 9,
            minute: 5,
        };
        assert_eq!(format_date(time), "06/12/2026 09:05");
        assert!(delete_profile_message("Um", 0, None).contains("não tem mundos"));
        assert!(delete_profile_message("Um", 1, None).contains("1 mundo da pasta"));
        assert!(delete_profile_message("Um", 3, None).contains("3 mundos da pasta"));
        assert!(delete_profile_message("Um", 3, None).contains("Lixeira"));
        let kept = delete_profile_message("Um", 0, Some(Path::new("escolhida")));
        assert!(kept.contains("'escolhida' não são apagados"));
        assert!(!kept.contains("não tem mundos"));
        assert!(delete_world_message("Ilha").contains("'Ilha'"));
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn launcher_worlds_screen_local_time_stays_near_universal_time() {
        let time = super::local_time(1_798_286_400).expect("converter");
        assert_eq!(time.year, 2026);
        assert_eq!(time.month, 12);
        assert!((25..=27).contains(&time.day));
    }
}
