use std::time::Duration;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::*;
use vox_desktop_ui::theme::{
    CONTROL_HEIGHT, studio_accent, studio_danger, studio_muted, studio_ok,
};
use vox_launcher_core::{
    GameContentVerifier, GameLaunchOptions, GameSession, GameStatus, LauncherError, PackState,
    StudioRequest, WorldLocation, WorldStore, build_pack, pack_state, profile_problems,
    resolve_load_order, start_studio,
};

use crate::app::LauncherApp;
use crate::dialogs::Modal;
use crate::worlds_screen::PlayDecision;

const GAME_POLL_INTERVAL: Duration = Duration::from_millis(500);
const PRIMARY_BUTTON_WIDTH: f32 = 112.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PackStatus {
    Unavailable,
    Problems,
    Ready,
    Outdated,
    Building,
    Failed(String),
}

impl PackStatus {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            PackStatus::Unavailable => "Indisponível",
            PackStatus::Problems => "Com problemas",
            PackStatus::Ready => "Pronto",
            PackStatus::Outdated => "Desatualizado",
            PackStatus::Building => "Montando",
            PackStatus::Failed(_) => "Erro",
        }
    }

    pub(crate) fn color(&self) -> Hsla {
        match self {
            PackStatus::Ready => studio_ok(),
            PackStatus::Building => studio_accent(),
            PackStatus::Problems | PackStatus::Failed(_) => studio_danger(),
            PackStatus::Unavailable | PackStatus::Outdated => studio_muted(),
        }
    }

    pub(crate) fn summary(&self) -> (&'static str, Hsla) {
        let text = match self {
            PackStatus::Unavailable => "",
            PackStatus::Problems => "✕ Perfil com problemas",
            PackStatus::Ready => "✓ Pacote pronto",
            PackStatus::Outdated => "Pacote desatualizado",
            PackStatus::Building => "Montando pacote…",
            PackStatus::Failed(_) => "✕ Erro no pacote",
        };
        (text, self.color())
    }
}

impl LauncherApp {
    pub(crate) fn is_running(&self, slug: &str) -> bool {
        self.session.as_ref().map(GameSession::slug) == Some(slug)
    }

    pub(crate) fn lock_reason(&self, slug: &str) -> Option<&'static str> {
        if self.is_running(slug) {
            Some("O jogo está aberto: feche-o para alterar este perfil.")
        } else if self.moving_worlds.is_some() {
            Some("Aguarde a mudança dos mundos terminar.")
        } else {
            None
        }
    }

    pub(crate) fn is_profile_locked(&self, slug: &str) -> bool {
        self.lock_reason(slug).is_some()
    }

    pub(crate) fn is_building(&self, slug: &str) -> bool {
        self.building.as_deref() == Some(slug)
    }

    pub(crate) fn pack_status_of(&self, slug: &str) -> PackStatus {
        if self.is_building(slug) {
            return PackStatus::Building;
        }
        let Some(stored) = self.store.find(slug) else {
            return PackStatus::Unavailable;
        };
        if !profile_problems(&stored.profile, &self.library).is_empty() {
            return PackStatus::Problems;
        }
        let Ok(mods) = resolve_load_order(&stored.profile, &self.library) else {
            return PackStatus::Problems;
        };
        if let Some(error) = self.build_errors.get(slug) {
            return PackStatus::Failed(error.clone());
        }
        match pack_state(&self.paths, slug, &mods) {
            PackState::Ready => PackStatus::Ready,
            PackState::Outdated => PackStatus::Outdated,
            PackState::Failed(error) => PackStatus::Failed(error),
        }
    }

    pub(crate) fn can_build(&self) -> bool {
        self.building.is_none()
            && self.moving_worlds.is_none()
            && self
                .selected_profile
                .as_deref()
                .is_some_and(|slug| self.store.find(slug).is_some() && !self.is_running(slug))
            && self.pack_status != PackStatus::Problems
    }

    pub(crate) fn build_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_build() {
            return;
        }
        if let Some(slug) = self.selected_profile.clone() {
            self.start_build(slug, None, window, cx);
        }
    }

    pub(crate) fn render_play_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let enabled = self.can_build() && self.session.is_none();
        Button::new("play")
            .primary()
            .label("Jogar")
            .h(px(CONTROL_HEIGHT))
            .w(px(PRIMARY_BUTTON_WIDTH))
            .disabled(!enabled)
            .on_click(cx.listener(|this, _, window, cx| {
                this.play_selected(window, cx);
            }))
            .into_any_element()
    }

    pub(crate) fn render_create_mod_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("create-mod")
            .primary()
            .label("Criar mod")
            .h(px(CONTROL_HEIGHT))
            .w(px(PRIMARY_BUTTON_WIDTH))
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_studio(StudioRequest::NewMod);
                cx.notify();
            }))
            .into_any_element()
    }

    pub(crate) fn open_studio(&mut self, request: StudioRequest) {
        match start_studio(&self.paths, request) {
            Ok(()) => self.report_info("Abrindo o Vox Mod Studio…"),
            Err(error) => self.report_error(error.to_string()),
        }
    }

    fn play_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_start_game() {
            return;
        }
        let Some(slug) = self.selected_profile.clone() else {
            return;
        };
        if let Some(location) = self.world_location(&slug)
            && location.is_missing()
        {
            let path = location.directory().to_path_buf();
            self.report_error(LauncherError::SavesDirectoryMissing { path }.to_string());
            cx.notify();
            return;
        }
        self.refresh_worlds();
        match self.play_decision_of(&slug) {
            Some(PlayDecision::CreateWorld) => self.open_new_world(true, window, cx),
            Some(PlayDecision::AlreadyOpen { name }) => {
                self.report_error(format!("O mundo '{name}' já está aberto."));
            }
            Some(PlayDecision::ConfirmMods { folder, lines }) => {
                self.profile_menu = None;
                self.modal = Some(Modal::ConfirmWorldMods {
                    slug,
                    folder,
                    lines,
                });
            }
            Some(PlayDecision::Start { folder }) => {
                self.launch_world(slug, folder, window, cx);
            }
            None => {}
        }
        cx.notify();
    }

    pub(crate) fn launch_world(
        &mut self,
        slug: String,
        world: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_start_game() {
            return;
        }
        self.select_world(&slug, &world);
        self.build_errors.remove(&slug);
        self.pack_status = self.pack_status_of(&slug);
        match self.pack_status {
            PackStatus::Ready => self.start_game(&slug, world, window, cx),
            PackStatus::Outdated | PackStatus::Failed(_) => {
                self.start_build(slug, Some(world), window, cx);
            }
            PackStatus::Unavailable | PackStatus::Problems | PackStatus::Building => {}
        }
        cx.notify();
    }

    fn can_start_game(&self) -> bool {
        self.session.is_none() && self.building.is_none() && self.moving_worlds.is_none()
    }

    fn start_build(
        &mut self,
        slug: String,
        play_after: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(stored) = self.store.find(&slug) else {
            return;
        };
        let name = stored.profile.name.clone();
        let verifier = GameContentVerifier {
            build: stored.profile.launch.build,
        };
        let Ok(mods) = resolve_load_order(&stored.profile, &self.library) else {
            return;
        };
        self.build_errors.remove(&slug);
        self.building = Some(slug.clone());
        if self.selected_profile.as_deref() == Some(slug.as_str()) {
            self.pack_status = PackStatus::Building;
        }
        self.report_info(format!("Montando o pacote de '{name}'…"));
        let paths = self.paths.clone();
        let build_slug = slug.clone();
        let task = cx.background_executor().spawn(async move {
            build_pack(&paths, &build_slug, &mods, &verifier).map_err(|error| error.to_string())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_build(slug, play_after, result, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_build(
        &mut self,
        slug: String,
        play_after: Option<String>,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.building = None;
        let succeeded = result.is_ok();
        match result {
            Ok(()) => self.report_info("Pacote montado."),
            Err(error) => {
                self.report_error("A montagem do pacote falhou. Veja os problemas do perfil.");
                self.build_errors.insert(slug.clone(), error);
            }
        }
        if let Some(selected) = self.selected_profile.clone() {
            self.pack_status = self.pack_status_of(&selected);
        }
        if succeeded && let Some(world) = play_after {
            if self.pack_status_of(&slug) == PackStatus::Ready {
                self.start_game(&slug, world, window, cx);
            } else {
                self.report_error("O perfil mudou durante a montagem. Clique em Jogar novamente.");
            }
        }
        cx.notify();
    }

    fn start_game(
        &mut self,
        slug: &str,
        world: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.is_some() {
            return;
        }
        let Some(stored) = self.store.find(slug) else {
            return;
        };
        let location = WorldLocation::new(&self.paths, stored);
        let recorded = WorldStore::load(&location).and_then(|worlds| {
            let mods = resolve_load_order(&stored.profile, &self.library).unwrap_or_default();
            if mods.is_empty() {
                return Ok(());
            }
            worlds.record_mods(&world, &mods)
        });
        if let Err(error) = recorded {
            self.report_error(error.to_string());
            cx.notify();
            return;
        }
        let options = GameLaunchOptions {
            worlds: location,
            launch: stored.profile.launch.clone(),
            record_events: stored.profile.record_events,
            world: Some(world),
        };
        match GameSession::start(&self.paths, &options) {
            Ok(session) => {
                self.session = Some(session);
                self.report_info(format!("Perfil '{}' iniciado.", stored.profile.name));
                self.refresh_worlds();
                self.watch_game(window, cx);
            }
            Err(error) => self.report_error(error.to_string()),
        }
        cx.notify();
    }

    fn watch_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                background.timer(GAME_POLL_INTERVAL).await;
                let running = this.update_in(cx, |this, window, cx| this.poll_game(window, cx));
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn poll_game(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        let slug = session.slug().to_string();
        match session.poll() {
            Ok(GameStatus::Running) => return true,
            Ok(GameStatus::Finished) => self.report_info("Jogo encerrado."),
            Ok(GameStatus::Failed { code, log_tail }) => {
                let code = code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "desconhecido".to_string());
                self.report_error(format!("O jogo encerrou com erro (código {code})."));
                self.profile_menu = None;
                self.modal = Some(Modal::GameFailure { code, log_tail });
            }
            Err(error) => self.report_error(error.to_string()),
        }
        self.session = None;
        if self.selected_profile.as_deref() == Some(slug.as_str()) {
            self.refresh_worlds();
            self.load_profile_settings(window, cx);
        }
        cx.notify();
        false
    }
}
