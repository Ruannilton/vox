use std::collections::BTreeMap;
use std::fs;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use vox_desktop_ui::controls::render_segmented;
use vox_desktop_ui::theme::{
    CONTROL_HEIGHT, RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, SPACE_4, studio_accent,
    studio_danger, studio_field, studio_muted,
};
use vox_launcher_core::{
    FlagAvailability, FlagDescriptor, FlagKind, FlagValue, GameBuild, GameLaunchOptions,
    LaunchSettings, StoredProfile, flag_catalog, game_arguments,
};

use crate::app::{LauncherApp, MONOSPACE_FONT, TEXT_SMALL, render_note, render_section_title};
use crate::profile_settings::{CONTROL_COLUMN_WIDTH, LOCKED_OPACITY};

const NUMBER_INPUT_WIDTH: f32 = 160.0;

type FlagValues = BTreeMap<String, FlagValue>;

pub(crate) struct LaunchState {
    inputs: BTreeMap<&'static str, Entity<InputState>>,
    errors: BTreeMap<&'static str, String>,
    synced: Option<(String, FlagValues)>,
    _subscriptions: Vec<Subscription>,
}

impl LaunchState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<LauncherApp>) -> Self {
        let mut inputs = BTreeMap::new();
        let mut subscriptions = Vec::new();
        for descriptor in flag_catalog() {
            let FlagKind::Number { default, .. } = descriptor.kind else {
                continue;
            };
            let input =
                cx.new(|cx| InputState::new(window, cx).placeholder(format!("padrão: {default}")));
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        this.commit_launch_number(descriptor, window, cx);
                    }
                },
            ));
            inputs.insert(descriptor.flag, input);
        }
        Self {
            inputs,
            errors: BTreeMap::new(),
            synced: None,
            _subscriptions: subscriptions,
        }
    }
}

impl LauncherApp {
    pub(crate) fn sync_launch_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .selected_stored_profile()
            .map(|stored| (stored.slug.clone(), stored.profile.launch.flags.clone()));
        if current == self.launch.synced {
            return;
        }
        for (flag, input) in &self.launch.inputs {
            let text = match current.as_ref().and_then(|(_, flags)| flags.get(*flag)) {
                Some(FlagValue::Number(number)) => number.to_string(),
                _ => String::new(),
            };
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        self.launch.errors.clear();
        self.launch.synced = current;
    }

    pub(crate) fn restore_default_launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.selected_profile.clone() else {
            return;
        };
        self.launch.synced = None;
        self.edit_profile(&slug, window, cx, |stored, _| {
            stored.profile.launch = LaunchSettings::default();
            Some("Build e flags restauradas para o padrão.".to_string())
        });
    }

    pub(crate) fn render_profile_launch(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(stored) = self.selected_stored_profile() else {
            return render_note("Nenhum perfil selecionado.", studio_muted());
        };
        let launch = &stored.profile.launch;
        let lock = self.lock_reason(&stored.slug);
        let locked = lock.is_some();
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_4))
            .max_w(px(CONTROL_COLUMN_WIDTH));
        if let Some(reason) = lock {
            content = content
                .opacity(LOCKED_OPACITY)
                .child(render_note(reason, studio_accent()));
        }
        content = content.child(self.render_build_choice(launch, cx));
        let mut flags = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_3))
            .child(render_section_title("Flags"));
        for descriptor in flag_catalog() {
            flags = flags.child(self.render_flag(descriptor, launch, locked, cx));
        }
        content
            .child(flags)
            .child(
                Checkbox::new("record-events")
                    .label("Gravar eventos do jogo")
                    .checked(stored.profile.record_events)
                    .disabled(locked)
                    .on_click(cx.listener(|this, checked: &bool, window, cx| {
                        let Some(slug) = this.selected_profile.clone() else {
                            return;
                        };
                        let checked = *checked;
                        this.edit_profile(&slug, window, cx, |stored, _| {
                            stored.profile.record_events = checked;
                            None
                        });
                    })),
            )
            .child(self.render_command(stored))
            .into_any_element()
    }

    fn selected_stored_profile(&self) -> Option<&StoredProfile> {
        self.selected_profile
            .as_deref()
            .and_then(|slug| self.store.find(slug))
    }

    fn set_launch_flag(
        &mut self,
        slug: &str,
        flag: &'static str,
        value: Option<FlagValue>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_profile(slug, window, cx, |stored, _| {
            let flags = &mut stored.profile.launch.flags;
            match value {
                Some(value) => flags.insert(flag.to_string(), value),
                None => flags.remove(flag),
            };
            None
        });
    }

    fn commit_launch_number(
        &mut self,
        descriptor: &'static FlagDescriptor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let FlagKind::Number {
            minimum, maximum, ..
        } = descriptor.kind
        else {
            return;
        };
        let Some(input) = self.launch.inputs.get(descriptor.flag) else {
            return;
        };
        let text = input.read(cx).value().trim().to_string();
        let number = text
            .parse::<u64>()
            .ok()
            .filter(|number| (minimum..=maximum).contains(number));
        if number.is_none() && !text.is_empty() {
            self.launch.errors.insert(
                descriptor.flag,
                format!("Erro: use um número inteiro entre {minimum} e {maximum}."),
            );
            cx.notify();
            return;
        }
        self.launch.errors.remove(descriptor.flag);
        let value = number.map(FlagValue::Number);
        let Some(stored) = self.selected_stored_profile() else {
            return;
        };
        if stored.profile.launch.flags.get(descriptor.flag) == value.as_ref() {
            cx.notify();
            return;
        }
        let slug = stored.slug.clone();
        self.set_launch_flag(&slug, descriptor.flag, value, window, cx);
    }

    fn choose_flag_directory(
        &mut self,
        flag: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(slug) = self.selected_profile.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            if let Some(handle) = rfd::AsyncFileDialog::new().pick_folder().await {
                let _ = this.update_in(cx, |this, window, cx| match handle.path().to_str() {
                    Some(path) => {
                        let value = FlagValue::Text(path.to_string());
                        this.set_launch_flag(&slug, flag, Some(value), window, cx);
                    }
                    None => {
                        this.report_error("O caminho desta pasta tem caracteres inválidos.");
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn render_build_choice(&self, launch: &LaunchSettings, cx: &mut Context<Self>) -> AnyElement {
        let active = match launch.build {
            GameBuild::Standard => 0,
            GameBuild::Debug => 1,
        };
        let selector = render_segmented(
            "game-build",
            &[("standard", "Padrão"), ("debug", "Debug")],
            active,
            |this: &mut Self, index, window, cx| {
                let Some(slug) = this.selected_profile.clone() else {
                    return;
                };
                let build = if index == 0 {
                    GameBuild::Standard
                } else {
                    GameBuild::Debug
                };
                this.edit_profile(&slug, window, cx, |stored, _| {
                    stored.profile.launch.build = build;
                    None
                });
            },
            cx,
        );
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .child(render_section_title("Build do jogo"))
            .child(div().flex().child(selector))
            .child(render_note(
                "A build de debug tem a API de debug, o journal de estado e o Tracy, e é mais lenta.",
                studio_muted(),
            ));
        let executable = self.paths.game_executable(launch.build);
        if !executable.is_file() {
            section = section.child(render_note(
                format!(
                    "Não encontrei '{}'. Compile o projeto com `vox launcher`.",
                    executable.display()
                ),
                studio_danger(),
            ));
        }
        let size = |build| {
            fs::metadata(self.paths.game_executable(build))
                .map(|metadata| metadata.len())
                .ok()
        };
        let standard = size(GameBuild::Standard);
        if standard.is_some() && standard == size(GameBuild::Debug) {
            section = section.child(render_note(
                "As builds Padrão e Debug são o mesmo programa. Para ter a Padrão otimizada, use `vox launcher --release`.",
                studio_accent(),
            ));
        }
        section.into_any_element()
    }

    fn render_flag(
        &self,
        descriptor: &'static FlagDescriptor,
        launch: &LaunchSettings,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let availability = launch.availability(descriptor);
        let disabled = locked || availability != FlagAvailability::Available;
        let flag = descriptor.flag;
        let value = launch.value(descriptor);
        let control = match descriptor.kind {
            FlagKind::Toggle => Checkbox::new(SharedString::from(format!("flag{flag}")))
                .label(descriptor.label)
                .checked(value == Some(&FlagValue::Enabled(true)))
                .disabled(disabled)
                .on_click(cx.listener(move |this, checked: &bool, window, cx| {
                    let Some(slug) = this.selected_profile.clone() else {
                        return;
                    };
                    let value = checked.then_some(FlagValue::Enabled(true));
                    this.set_launch_flag(&slug, flag, value, window, cx);
                }))
                .into_any_element(),
            FlagKind::Number { .. } => {
                let mut row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(SPACE_2))
                    .child(div().flex_1().min_w_0().child(descriptor.label));
                if let Some(input) = self.launch.inputs.get(flag) {
                    row = row.child(
                        div()
                            .w(px(NUMBER_INPUT_WIDTH))
                            .h(px(CONTROL_HEIGHT))
                            .bg(studio_field())
                            .rounded(px(RADIUS_CONTROL))
                            .font_family(MONOSPACE_FONT)
                            .child(Input::new(input).disabled(disabled)),
                    );
                }
                row.into_any_element()
            }
            FlagKind::Directory => {
                let directory = match value {
                    Some(FlagValue::Text(path)) => path.clone(),
                    _ => "Padrão do jogo".to_string(),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_1))
                    .child(descriptor.label)
                    .child(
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
                                    .font_family(MONOSPACE_FONT)
                                    .text_size(px(TEXT_SMALL))
                                    .child(directory),
                            )
                            .child(
                                Button::new(SharedString::from(format!("choose{flag}")))
                                    .label("Escolher…")
                                    .h(px(CONTROL_HEIGHT))
                                    .disabled(disabled)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.choose_flag_directory(flag, window, cx);
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("clear{flag}")))
                                    .label("Limpar")
                                    .h(px(CONTROL_HEIGHT))
                                    .disabled(disabled || value.is_none())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(slug) = this.selected_profile.clone() {
                                            this.set_launch_flag(&slug, flag, None, window, cx);
                                        }
                                    })),
                            ),
                    )
                    .into_any_element()
            }
        };
        let mut row = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_1))
            .child(control)
            .child(render_note(descriptor.description, studio_muted()));
        let reason = match availability {
            FlagAvailability::Available => None,
            FlagAvailability::NeedsDebugBuild => Some("Só vale na build de debug.".to_string()),
            FlagAvailability::NeedsFlag(required) => {
                Some(format!("Ligue antes '{}'.", required.label))
            }
        };
        if let Some(reason) = reason {
            row = row.child(render_note(reason, studio_accent()));
        }
        if let Some(error) = self.launch.errors.get(flag) {
            row = row.child(render_note(error.clone(), studio_danger()));
        }
        row.into_any_element()
    }

    fn render_command(&self, stored: &StoredProfile) -> AnyElement {
        let Some(worlds) = self.world_location(&stored.slug) else {
            return div().into_any_element();
        };
        let options = GameLaunchOptions {
            worlds,
            launch: stored.profile.launch.clone(),
            record_events: stored.profile.record_events,
            world: self.selected_world(),
        };
        let program = self.paths.game_executable(options.launch.build);
        let mut words: Vec<String> = program
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .into_iter()
            .collect();
        words.extend(
            game_arguments(&self.paths, &options)
                .iter()
                .map(|argument| {
                    let argument = argument.to_string_lossy();
                    if argument.contains(' ') {
                        format!("\"{argument}\"")
                    } else {
                        argument.into_owned()
                    }
                }),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .child(render_section_title("Comando"))
            .child(
                div()
                    .p(px(SPACE_2))
                    .rounded(px(RADIUS_CONTROL))
                    .bg(studio_field())
                    .font_family(MONOSPACE_FONT)
                    .text_size(px(TEXT_SMALL))
                    .child(words.join(" ")),
            )
            .into_any_element()
    }
}
