use std::fs;
use std::path::{Path, PathBuf};

use tracing::error;
use vox_engine::cli::CliOptions;
use vox_engine::config::{CONFIG_DEFAULT_PATH, Config, ConfigError};
use vox_engine::content_check::check_content;
use vox_engine::debug_paths::DebugPaths;
use vox_engine::events::EventBus;
use vox_engine::logging::{LogGuard, init_logging};

use crate::ENGINE_VERSION;
use crate::voxapp::utils::{effective_pack_path, resolve_shader_path};

const UI_MESH_MODULE: &str = "build_ui_mesh.mesh.spv";
const UI_VERTEX_MODULE: &str = "ui_shape_vertex.vertex.spv";

pub(crate) struct VoxAppConfig {
    pub cli: CliOptions,
    pub config: Config,
    pub config_path: PathBuf,
    pub shader_dir: PathBuf,
    pub telemetry_dir: PathBuf,
    pub tracy_dir: PathBuf,
    pub ui_spirv: Vec<u8>,
    pub ui_mesh_spirv: Vec<u8>,
    pub ui_vertex_spirv: Vec<u8>,
    pub events: EventBus,
    pub log_guard: LogGuard,
}

impl VoxAppConfig {
    pub(crate) fn new(cli: CliOptions) -> Self {
        let paths = match DebugPaths::init(ENGINE_VERSION) {
            Ok(paths) => paths,
            Err(err) => {
                eprintln!("Falha ao criar debug/<version>/: {}", err);
                std::process::exit(1);
            }
        };

        let log_guard = match init_logging(&paths.log_path) {
            Ok(guard) => guard,
            Err(err) => {
                eprintln!("Falha ao inicializar logging: {}", err);
                std::process::exit(1);
            }
        };

        let config_path = cli
            .config_path
            .clone()
            .unwrap_or_else(|| PathBuf::from(CONFIG_DEFAULT_PATH));
        let config = match load_config(&cli) {
            Ok(config) => config,
            Err(err) => {
                error!("Falha ao carregar configuracao: {}", err);
                eprintln!("[ERROR] Falha ao carregar configuracao: {}", err);
                std::process::exit(1);
            }
        };

        let ui_spv_path = resolve_shader_path("ui.spv");

        let shader_dir = shader_directory(&ui_spv_path);

        let ui_spirv = read_shader_or_exit(&ui_spv_path);
        let ui_mesh_spirv = read_shader_or_exit(&shader_dir.join(UI_MESH_MODULE));
        let ui_vertex_spirv = read_shader_or_exit(&shader_dir.join(UI_VERTEX_MODULE));

        let mut events = EventBus::new(
            cli.record_enabled,
            cli.record_path.clone(),
            cli.exit_after_replay,
            paths.events_directory.clone(),
        );

        if let Some(replay_path) = cli.replay_path.as_ref()
            && let Err(err) = events.load_replay(replay_path)
        {
            error!("Falha ao carregar replay: {}", err);
            eprintln!(
                "[ERROR] Falha ao carregar replay (json inválido na primeira linha): {}",
                err
            );
            std::process::exit(1);
        }

        #[cfg(debug_assertions)]
        if cli.journal_enabled {
            match vox_engine::debug::journal::start(
                &cli,
                &config,
                ENGINE_VERSION,
                &paths.version_directory,
            ) {
                Ok(session) => tracing::info!("Journal em {}", session.directory().display()),
                Err(err) => error!("Falha ao abrir o journal: {}", err),
            }
        }

        Self {
            cli,
            config,
            config_path,
            shader_dir,
            telemetry_dir: paths.telemetry_directory.clone(),
            tracy_dir: paths.tracy_directory.clone(),
            ui_spirv,
            ui_mesh_spirv,
            ui_vertex_spirv,
            events,
            log_guard,
        }
    }
}

pub(crate) fn parse_cli() -> CliOptions {
    match CliOptions::parse_env() {
        Ok(options) => options,
        Err(err) => {
            eprintln!("[ERROR] Erro de CLI: {}", err);
            std::process::exit(1);
        }
    }
}

pub(crate) fn run_content_check(cli: &CliOptions) -> i32 {
    let config = match load_config(cli) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("[ERROR] Falha ao carregar configuracao: {}", err);
            return 1;
        }
    };
    let shader_dir = shader_directory(&resolve_shader_path("ui.spv"));
    let pack_path = effective_pack_path(&config, cli);
    match check_content(&config, &shader_dir, &pack_path) {
        Ok(_) => 0,
        Err(err) => {
            eprintln!("[ERROR] Falha na conferencia do conteudo: {}", err);
            1
        }
    }
}

fn load_config(cli: &CliOptions) -> Result<Config, ConfigError> {
    let mut config = Config::load(cli.config_path.as_deref())?;
    if let Some(preference) = cli.geometry_pipeline {
        config.geometry_pipeline = preference;
    }
    config.with_mesh_shader_available(true)
}

fn shader_directory(ui_spv_path: &Path) -> PathBuf {
    ui_spv_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn read_shader_or_exit(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|err| {
        error!("Falha ao ler '{}': {}", path.display(), err);
        std::process::exit(1);
    })
}
