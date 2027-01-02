use std::collections::{BTreeMap, HashMap};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use vox_desktop_ui::controls::{render_segmented, render_vertical_resize_handle};
use vox_desktop_ui::theme::{
    INSPECTOR_MAX_WIDTH, INSPECTOR_MIN_WIDTH, MIN_WINDOW_WIDTH, NAV_MAX_WIDTH, NAV_MIN_WIDTH,
    SPACE_1, SPACE_2, SPACE_3, SPACE_4, STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT, studio_accent,
    studio_bg, studio_border, studio_danger, studio_muted, studio_ok, studio_surface, studio_text,
};
use vox_gpu_support::{GeometrySupport, query_geometry_support};
use vox_launcher_core::{
    GameSession, LauncherPaths, LauncherPreferences, ModLibrary, ProfileModRow, ProfileProblem,
    ProfileStore, WorldStore,
};

use crate::dialogs::{Modal, ProfileMenu};
use crate::geometry_options::device_problems;
use crate::launch_screen::LaunchState;
use crate::mods_screen::ModsState;
use crate::profile_mods::VersionSelect;
use crate::profile_settings::SettingsState;
use crate::runtime::PackStatus;
use crate::worlds_screen::{WorldMenu, WorldRow};

pub(crate) const TEXT_SMALL: f32 = 12.0;
pub(crate) const TEXT_BODY: f32 = 13.0;
pub(crate) const TEXT_SECTION: f32 = 15.0;
pub(crate) const MONOSPACE_FONT: &str = "JetBrains Mono";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    Profiles,
    Mods,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProfileTab {
    Worlds,
    Mods,
    Settings,
    Launch,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum DragMode {
    None,
    Navigation {
        start_x: f32,
        start_width: f32,
    },
    Inspector {
        start_x: f32,
        start_width: f32,
    },
    Scrub {
        section: &'static str,
        key: &'static str,
        start_x: f32,
        start_value: f32,
    },
}

struct StatusMessage {
    text: String,
    is_error: bool,
}

pub(crate) struct LauncherApp {
    pub(crate) paths: LauncherPaths,
    pub(crate) library: ModLibrary,
    pub(crate) store: ProfileStore,
    pub(crate) preferences: LauncherPreferences,
    pub(crate) screen: Screen,
    pub(crate) profile_tab: ProfileTab,
    pub(crate) selected_profile: Option<String>,
    pub(crate) rows: Vec<ProfileModRow>,
    pub(crate) problems: Vec<ProfileProblem>,
    pub(crate) pack_status: PackStatus,
    pub(crate) building: Option<String>,
    pub(crate) build_errors: HashMap<String, String>,
    pub(crate) session: Option<GameSession>,
    pub(crate) version_selects: BTreeMap<String, VersionSelect>,
    pub(crate) settings: SettingsState,
    pub(crate) launch: LaunchState,
    pub(crate) moving_worlds: Option<String>,
    pub(crate) mods: ModsState,
    pub(crate) modal: Option<Modal>,
    pub(crate) profile_menu: Option<ProfileMenu>,
    pub(crate) worlds: Option<WorldStore>,
    pub(crate) world_rows: Vec<WorldRow>,
    pub(crate) world_menu: Option<WorldMenu>,
    pub(crate) world_name_input: Entity<InputState>,
    pub(crate) seed_input: Entity<InputState>,
    pub(crate) profile_filter: Entity<InputState>,
    pub(crate) mod_filter: Entity<InputState>,
    pub(crate) content_filter: Entity<InputState>,
    pub(crate) name_input: Entity<InputState>,
    pub(crate) drag_mode: DragMode,
    pub(crate) video_memory: Option<u64>,
    pub(crate) geometry_support: Option<GeometrySupport>,
    pub(crate) device_problems: Vec<String>,
    status: Option<StatusMessage>,
    pub(crate) focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl LauncherApp {
    pub(crate) fn new(paths: LauncherPaths, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let preferences = LauncherPreferences::load(&paths);
        let profile_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar…"));
        let mod_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar…"));
        let content_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar no mod…"));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Nome do perfil"));
        let world_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Nome do mundo"));
        let seed_input = cx.new(|cx| InputState::new(window, cx).placeholder("Semente (opcional)"));
        let mut subscriptions = Vec::new();
        for filter in [&profile_filter, &mod_filter, &content_filter] {
            subscriptions.push(cx.subscribe_in(
                filter,
                window,
                |_, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                },
            ));
        }
        for input in [&name_input, &world_name_input, &seed_input] {
            subscriptions.push(cx.subscribe_in(
                input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. })
                        && this.modal.as_ref().is_some_and(Modal::asks_name)
                    {
                        this.confirm_modal(window, cx);
                    }
                },
            ));
        }
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.reload(window, cx);
            }
        }));
        let settings = SettingsState::new(window, cx);
        let launch = LaunchState::new(window, cx);
        let mods = ModsState::new(window, cx);
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let mut app = Self {
            selected_profile: preferences.last_profile.clone(),
            paths,
            library: ModLibrary::default(),
            store: ProfileStore::default(),
            preferences,
            screen: Screen::Profiles,
            profile_tab: ProfileTab::Worlds,
            rows: Vec::new(),
            problems: Vec::new(),
            pack_status: PackStatus::Unavailable,
            building: None,
            build_errors: HashMap::new(),
            session: None,
            version_selects: BTreeMap::new(),
            settings,
            launch,
            moving_worlds: None,
            mods,
            modal: None,
            profile_menu: None,
            worlds: None,
            world_rows: Vec::new(),
            world_menu: None,
            world_name_input,
            seed_input,
            profile_filter,
            mod_filter,
            content_filter,
            name_input,
            drag_mode: DragMode::None,
            video_memory: crate::video_memory::dedicated_video_memory(),
            geometry_support: None,
            device_problems: Vec::new(),
            status: None,
            focus_handle,
            _subscriptions: subscriptions,
        };
        app.reload(window, cx);
        app.query_geometry_support(window, cx);
        app
    }

    fn query_geometry_support(&self, window: &mut Window, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async move { query_geometry_support() });
        cx.spawn_in(window, async move |this, cx| {
            let support = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.device_problems = device_problems(support.as_ref(), this.video_memory);
                this.geometry_support = support;
                this.load_profile_settings(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match ModLibrary::scan(&self.paths) {
            Ok(library) => self.library = library,
            Err(error) => self.report_error(error.to_string()),
        }
        match ProfileStore::load(&self.paths, &self.library) {
            Ok(store) => self.store = store,
            Err(error) => self.report_error(error.to_string()),
        }
        let selection_exists = self.selected_profile.as_deref().is_some_and(|slug| {
            self.store.find(slug).is_some()
                || self
                    .store
                    .unreadable()
                    .iter()
                    .any(|entry| entry.slug == slug)
        });
        if !selection_exists {
            self.selected_profile = self
                .store
                .profiles()
                .first()
                .map(|stored| stored.slug.clone());
        }
        self.refresh_profile(window, cx);
        self.load_profile_settings(window, cx);
        self.refresh_mod_selection(window, cx);
        cx.notify();
    }

    pub(crate) fn select_profile(
        &mut self,
        slug: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.status = None;
        if self.selected_profile.as_deref() != Some(slug.as_str()) {
            self.profile_tab = ProfileTab::Worlds;
        }
        self.selected_profile = Some(slug.clone());
        self.preferences.last_profile = Some(slug);
        self.save_preferences();
        self.refresh_profile(window, cx);
        self.load_profile_settings(window, cx);
        cx.notify();
    }

    pub(crate) fn report_info(&mut self, text: impl Into<String>) {
        self.status = Some(StatusMessage {
            text: text.into(),
            is_error: false,
        });
    }

    pub(crate) fn report_error(&mut self, text: impl Into<String>) {
        let text = text.into();
        tracing::warn!("{text}");
        self.status = Some(StatusMessage {
            text,
            is_error: true,
        });
    }

    pub(crate) fn save_preferences(&mut self) {
        if let Err(error) = self.preferences.save(&self.paths) {
            self.report_error(error.to_string());
        }
    }

    fn switch_screen(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        self.screen = screen;
        self.status = None;
        self.profile_menu = None;
        self.world_menu = None;
        self.settings.limits_popover = None;
        self.refresh_mod_selection(window, cx);
        cx.notify();
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let command = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        if key.eq_ignore_ascii_case("escape") {
            self.close_modal(window, cx);
            self.profile_menu = None;
            self.world_menu = None;
            self.settings.limits_popover = None;
            cx.notify();
            return;
        }
        if command && key.eq_ignore_ascii_case("f") && self.modal.is_none() {
            let filter = match self.screen {
                Screen::Profiles => &self.profile_filter,
                Screen::Mods => &self.mod_filter,
            };
            filter.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = f32::from(event.position.x);
        match self.drag_mode {
            DragMode::None => return,
            DragMode::Navigation {
                start_x,
                start_width,
            } => {
                self.preferences.navigation_width =
                    (start_width + position - start_x).clamp(NAV_MIN_WIDTH, NAV_MAX_WIDTH);
            }
            DragMode::Inspector {
                start_x,
                start_width,
            } => {
                self.preferences.inspector_width = (start_width + start_x - position)
                    .clamp(INSPECTOR_MIN_WIDTH, INSPECTOR_MAX_WIDTH);
            }
            DragMode::Scrub {
                section,
                key,
                start_x,
                start_value,
            } => {
                self.scrub_setting(
                    (section, key),
                    start_value,
                    position - start_x,
                    event.modifiers.shift,
                    window,
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn handle_mouse_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.drag_mode, DragMode::None) {
            DragMode::None => return,
            DragMode::Navigation { .. } | DragMode::Inspector { .. } => self.save_preferences(),
            DragMode::Scrub { section, key, .. } => {
                self.commit_number((section, key), window, cx);
            }
        }
        cx.notify();
    }

    fn render_top_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut bar = div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(TOP_BAR_HEIGHT))
            .flex_none()
            .px(px(SPACE_4))
            .gap(px(SPACE_2))
            .bg(studio_surface())
            .border_b_1()
            .border_color(studio_border())
            .child(
                div()
                    .text_size(px(TEXT_SECTION))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pr(px(SPACE_3))
                    .child("Vox"),
            );
        for (screen, title) in [(Screen::Profiles, "Perfis"), (Screen::Mods, "Mods")] {
            let mut tab = div()
                .id(SharedString::from(format!("screen-tab-{title}")))
                .flex()
                .items_center()
                .h(px(TOP_BAR_HEIGHT))
                .px(px(SPACE_3))
                .cursor_pointer()
                .child(title)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.switch_screen(screen, window, cx);
                }));
            tab = if self.screen == screen {
                tab.font_weight(FontWeight::SEMIBOLD)
                    .border_b_2()
                    .border_color(studio_accent())
            } else {
                tab.text_color(studio_muted())
                    .hover(|style| style.text_color(studio_text()))
            };
            bar = bar.child(tab);
        }
        bar = bar.child(div().flex_1());
        match self.screen {
            Screen::Profiles => {
                let (label, color) = self.pack_status.summary();
                bar = bar
                    .child(
                        div()
                            .text_size(px(TEXT_SMALL))
                            .text_color(color)
                            .px(px(SPACE_2))
                            .child(label),
                    )
                    .child(self.render_play_button(cx));
            }
            Screen::Mods => bar = bar.child(self.render_create_mod_button(cx)),
        }
        bar.into_any_element()
    }

    fn render_status_bar(&self) -> AnyElement {
        let context = match self.screen {
            Screen::Profiles => self.profiles_context(),
            Screen::Mods => self.mods_context(),
        };
        let mut bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(SPACE_3))
            .h(px(STATUS_BAR_HEIGHT))
            .flex_none()
            .px(px(SPACE_2))
            .border_t_1()
            .border_color(studio_border())
            .text_size(px(TEXT_SMALL))
            .text_color(studio_muted())
            .child(div().flex_shrink_0().child(context));
        if self.session.is_some() {
            bar = bar.child(
                div()
                    .flex_shrink_0()
                    .text_color(studio_ok())
                    .child("Jogo aberto"),
            );
        }
        if let Some(status) = &self.status {
            let color = if status.is_error {
                studio_danger()
            } else {
                studio_muted()
            };
            bar = bar.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(color)
                    .child(status.text.clone()),
            );
        }
        bar.into_any_element()
    }
}

impl Render for LauncherApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let show_inspector = window.viewport_size().width >= px(MIN_WINDOW_WIDTH);
        let (navigation, workspace, inspector) = match self.screen {
            Screen::Profiles => (
                self.render_profile_navigation(cx),
                self.render_profile_workspace(cx),
                self.render_profile_inspector(cx),
            ),
            Screen::Mods => (
                self.render_mod_navigation(cx),
                self.render_mod_workspace(cx),
                self.render_mod_inspector(cx),
            ),
        };

        let mut body = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .h_full()
                    .w(px(self.preferences.navigation_width))
                    .bg(studio_surface())
                    .child(navigation),
            )
            .child(render_vertical_resize_handle(
                "navigation-resize",
                |this: &mut Self, start_x, _, _| {
                    this.drag_mode = DragMode::Navigation {
                        start_x,
                        start_width: this.preferences.navigation_width,
                    };
                },
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(workspace),
            );
        if show_inspector {
            body = body
                .child(render_vertical_resize_handle(
                    "inspector-resize",
                    |this: &mut Self, start_x, _, _| {
                        this.drag_mode = DragMode::Inspector {
                            start_x,
                            start_width: this.preferences.inspector_width,
                        };
                    },
                    cx,
                ))
                .child(
                    div()
                        .id("inspector")
                        .flex()
                        .flex_col()
                        .flex_none()
                        .h_full()
                        .w(px(self.preferences.inspector_width))
                        .p(px(SPACE_4))
                        .gap(px(SPACE_3))
                        .bg(studio_surface())
                        .overflow_y_scroll()
                        .child(inspector),
                );
        }

        let mut root = div()
            .id("launcher-root")
            .relative()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key(event, window, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.handle_mouse_move(event, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.handle_mouse_up(window, cx);
                }),
            )
            .flex()
            .flex_col()
            .size_full()
            .bg(studio_bg())
            .text_color(studio_text())
            .text_size(px(TEXT_BODY))
            .child(self.render_top_bar(cx))
            .child(body)
            .child(self.render_status_bar());
        if let Some(overlay) = self.render_overlay(cx) {
            root = root.child(overlay);
        }
        root
    }
}

pub(crate) fn counted(count: usize, singular: &str, plural: &str) -> String {
    let noun = if count == 1 { singular } else { plural };
    format!("{count} {noun}")
}

pub(crate) fn render_tab_switch(active: ProfileTab, cx: &mut Context<LauncherApp>) -> AnyElement {
    let index = match active {
        ProfileTab::Worlds => 0,
        ProfileTab::Mods => 1,
        ProfileTab::Settings => 2,
        ProfileTab::Launch => 3,
    };
    render_segmented(
        "profile-tab",
        &[
            ("worlds", "Mundos"),
            ("mods", "Mods do perfil"),
            ("settings", "Configurações"),
            ("launch", "Inicialização"),
        ],
        index,
        |this: &mut LauncherApp, selected, _, cx| {
            this.profile_tab = match selected {
                0 => ProfileTab::Worlds,
                1 => ProfileTab::Mods,
                2 => ProfileTab::Settings,
                _ => ProfileTab::Launch,
            };
            cx.notify();
        },
        cx,
    )
    .into_any_element()
}

pub(crate) fn render_section_title(title: impl Into<SharedString>) -> AnyElement {
    div()
        .text_size(px(TEXT_SECTION))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
        .into_any_element()
}

pub(crate) fn render_property(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    color: Hsla,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap(px(SPACE_2))
        .child(div().text_color(studio_muted()).child(label.into()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_end()
                .text_color(color)
                .child(value.into()),
        )
        .into_any_element()
}

pub(crate) fn render_note(text: impl Into<SharedString>, color: Hsla) -> AnyElement {
    div()
        .py(px(SPACE_1))
        .text_size(px(TEXT_SMALL))
        .text_color(color)
        .child(text.into())
        .into_any_element()
}
