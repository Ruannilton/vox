use std::fs;
use std::path::PathBuf;

use tracing::error;
use vox_engine::cli::CliOptions;
use vox_engine::config::{CONFIG_DEFAULT_PATH, Config};
use vox_engine::debug_paths::DebugPaths;
use vox_engine::events::EventBus;
use vox_engine::logging::{LogGuard, init_logging};

use crate::ENGINE_VERSION;
use crate::voxapp::utils::resolve_shader_path;

pub struct VoxAppConfig {
    pub cli: CliOptions,
    pub config: Config,
    pub config_path: PathBuf,
    pub shader_dir: PathBuf,
    pub telemetry_dir: PathBuf,
    pub ui_spirv: Vec<u8>,
    pub events: EventBus,
    pub log_guard: LogGuard,
}

impl VoxAppConfig {
    pub fn new() -> Self {
        let cli = match CliOptions::parse_env() {
            Ok(options) => options,
            Err(err) => {
                eprintln!("[ERROR] Erro de CLI: {}", err);
                std::process::exit(1);
            }
        };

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
        let config = match Config::load(cli.config_path.as_deref()) {
            Ok(config) => config,
            Err(err) => {
                error!("Falha ao carregar configuracao: {}", err);
                eprintln!("[ERROR] Falha ao carregar configuracao: {}", err);
                std::process::exit(1);
            }
        };

        let ui_spv_path = resolve_shader_path("ui.spv");

        let shader_dir = ui_spv_path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));

        let ui_spirv = match fs::read(&ui_spv_path) {
            Ok(bytes) => bytes,
            Err(err) => {
                error!("Falha ao ler '{}': {}", ui_spv_path.display(), err);
                std::process::exit(1);
            }
        };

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

        Self {
            cli,
            config,
            config_path,
            shader_dir,
            telemetry_dir: paths.telemetry_directory.clone(),
            ui_spirv,
            events,
            log_guard,
        }
    }
}
