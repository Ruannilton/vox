mod app;
mod consumption;
mod dialogs;
mod geometry_options;
mod launch_screen;
mod mods_screen;
mod profile_mods;
mod profile_settings;
mod profiles_screen;
mod runtime;
mod textures;
mod video_memory;
mod worlds_screen;

use std::path::{Path, PathBuf};

use gpui_kit::{AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use vox_desktop_ui::theme::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, apply_studio_theme};
use vox_launcher_core::{LauncherPaths, LauncherPreferences, ModLibrary, ProfileStore};

use crate::app::LauncherApp;

const WINDOW_TITLE: &str = "Vox Launcher";
const WINDOW_WIDTH: f32 = 1440.0;
const WINDOW_HEIGHT: f32 = 900.0;

fn main() {
    tracing_subscriber::fmt::init();
    let paths = LauncherPaths::new(root_directory());

    if std::env::args().nth(1).as_deref() == Some("--smoke-test") {
        if let Err(error) = run_smoke_test(&paths) {
            eprintln!("SMOKE TEST FALHOU: {error}");
            std::process::exit(1);
        }
        println!("SMOKE TEST OK");
        return;
    }

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            apply_studio_theme(cx);
            let bounds = Bounds::centered(None, size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT))),
                titlebar: Some(TitlebarOptions {
                    title: Some(WINDOW_TITLE.into()),
                    ..TitlebarOptions::default()
                }),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| LauncherApp::new(paths, window, cx))
            })
            .expect("falha ao abrir a janela do Vox Launcher");
        });
}

fn root_directory() -> PathBuf {
    let executable_directory = std::env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    development_root(&executable_directory).unwrap_or(executable_directory)
}

fn development_root(executable_directory: &Path) -> Option<PathBuf> {
    let target_directory = executable_directory
        .ancestors()
        .find(|ancestor| ancestor.file_name().is_some_and(|name| name == "target"))?;
    let binary_directory = target_directory.parent()?.join("bin");
    binary_directory.is_dir().then_some(binary_directory)
}

fn run_smoke_test(paths: &LauncherPaths) -> Result<(), String> {
    if !paths.root().is_dir() {
        return Err(format!(
            "pasta raiz '{}' não encontrada",
            paths.root().display()
        ));
    }
    let library = ModLibrary::scan(paths).map_err(|error| error.to_string())?;
    if paths.profiles_directory().is_dir() {
        ProfileStore::load(paths, &library).map_err(|error| error.to_string())?;
    }
    LauncherPreferences::load(paths);
    if vox_config::setting_catalog().is_empty() {
        return Err("catálogo de configurações vazio".to_string());
    }
    vox_config::default_cost_table();
    vox_config::Config::parse_from_str("", "padrão").map_err(|error| error.to_string())?;
    Ok(())
}
