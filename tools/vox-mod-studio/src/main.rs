mod arguments;
mod atmosphere_model;
mod audio_fields;
mod audio_model;
mod audio_preview;
mod disk_index;
mod docs_launcher;
pub mod ecs_codegen;
mod ecs_disk;
mod ecs_model;
mod ecs_modules;
mod gl_context;
mod gl_renderer;
mod ide_project;
mod io;
mod item_folders;
mod mob_spawn_model;
mod model;
mod noise_preview;
mod ore_model;
mod ore_preview;
mod presets;
mod slang_validator;
mod texture_frames;
mod ui;
mod vegetation_model;
mod vegetation_preview;
mod vegetation_rules;
mod voxel_picker;
mod wasm_compiler;
mod wasm_simulator;
mod wfc_structure;

use std::borrow::Cow;
use std::path::PathBuf;

use gpui_kit::{AppContext, AssetSource, Bounds, SharedString, WindowBounds, WindowOptions, px, size};

use crate::arguments::StudioArguments;
use crate::gl_renderer::{GlSceneRenderer, OrbitCamera};
use crate::io::{export_vmod_file, load_mod_directory};
use crate::model::{ModProject, ValidationSeverity, validate_project};
use crate::noise_preview::{NoisePreviewParams, generate_noise_preview};
use crate::ui::app_shell::VoxModStudioApp;

gpui_kit::assets::icon_assets!(
    ToolIcons,
    [Box, Eraser, FolderPlus, Paintbrush, Pipette]
);

struct StudioAssets;

impl AssetSource for StudioAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match ToolIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ToolIcons.list(path)?);
        Ok(paths)
    }
}

fn main() {
    tracing_subscriber::fmt::init();
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.first().map(String::as_str) == Some("--smoke-test") {
        if let Err(err) = run_smoke_test() {
            eprintln!("SMOKE TEST FALHOU: {err}");
            std::process::exit(1);
        }
        println!("SMOKE TEST OK");
        return;
    }

    if args.first().map(String::as_str) == Some("--export-vmod") {
        if args.len() < 3 {
            eprintln!("Uso: vox-mod-studio --export-vmod <dir_mod> <saida.vmod>");
            std::process::exit(1);
        }
        let dir = PathBuf::from(&args[1]);
        let out = PathBuf::from(&args[2]);
        let project = load_mod_directory(&dir).expect("falha ao carregar diretorio do mod");
        export_vmod_file(&project, &out).expect("falha ao exportar .vmod");
        println!("EXPORT OK: {}", out.display());
        return;
    }

    let studio_arguments = match StudioArguments::parse(args) {
        Ok(studio_arguments) => studio_arguments,
        Err(err) => {
            eprintln!("{err}");
            eprintln!("Uso: vox-mod-studio [--new] [--library <pasta>] [caminho_do_mod]");
            std::process::exit(1);
        }
    };
    gpui_kit::application()
        .with_assets(StudioAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            crate::ui::theme::apply_studio_theme(cx);
            let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1280.0), px(720.0))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| VoxModStudioApp::new(studio_arguments, window, cx))
            })
            .expect("falha ao abrir janela do Vox Mod Studio");
        });
}

fn run_smoke_test() -> Result<(), String> {
    let core_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
    let project = if core_dir.join("mod.json").is_file() {
        load_mod_directory(&core_dir).map_err(|e| e.to_string())?
    } else {
        ModProject::new_starter()
    };

    let errors: Vec<_> = validate_project(&project)
        .into_iter()
        .filter(|i| i.severity == ValidationSeverity::Error)
        .collect();
    if !errors.is_empty() {
        return Err(format!("erros de validacao: {:?}", errors));
    }

    let mut renderer = GlSceneRenderer::create(256, 256)?;
    let block_cam = OrbitCamera::for_block();
    let block_pixels =
        renderer.render_block_preview(&project.blocks[0], &project, &block_cam, 0.0, 256, 256)?;
    if block_pixels.len() != 256 * 256 * 4 {
        return Err("tamanho inesperado do framebuffer de bloco".to_string());
    }

    let struct_cam = OrbitCamera::for_structure(project.static_structures[0].size);
    let struct_pixels = renderer.render_structure_preview(
        &project.static_structures[0],
        &project,
        &struct_cam,
        None,
        None,
        None,
        None,
        None,
        &[],
        256,
        256,
    )?;
    if struct_pixels.len() != 256 * 256 * 4 {
        return Err("tamanho inesperado do framebuffer de estrutura".to_string());
    }

    let noise_out = generate_noise_preview(&project, 0, &NoisePreviewParams::default());
    if noise_out.bgra_2d.is_empty() || noise_out.bgra_cross_section.is_empty() {
        return Err("preview de ruido vazio".to_string());
    }

    renderer.rebuild_biome_chunk_128(&project, 0, &NoisePreviewParams::default());
    let chunk_cam = OrbitCamera::for_biome_chunk_128();
    let chunk_pixels = renderer.render_biome_chunk_128_preview(&chunk_cam, false, 256, 256)?;
    if chunk_pixels.len() != 256 * 256 * 4 {
        return Err("tamanho inesperado do framebuffer do chunk 128x128".to_string());
    }
    Ok(())
}
