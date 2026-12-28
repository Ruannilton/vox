use std::env::consts::EXE_SUFFIX;
use std::ffi::OsString;
use std::fs;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use tracing::{info, warn};
use vox_engine::cli::CliOptions;
use vox_engine::debug_paths::local_timestamp_name;

const DEFAULT_TRACY_ADDRESS: &str = "127.0.0.1";
const DEFAULT_TRACY_PORT: u16 = 8086;
const TRACY_PORT_ENV_VAR: &str = "TRACY_PORT";
const CAPTURE_BINARY_NAME: &str = "tracy-capture";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) struct TracyCaptureSession {
    child: Child,
    output_path: PathBuf,
    allow_finish_on_drop: bool,
}

impl TracyCaptureSession {
    pub(crate) fn start(cli: &CliOptions, default_tracy_directory: &Path) -> Option<Self> {
        if !cli.tracy_headless {
            return None;
        }
        if !cfg!(feature = "tracy") {
            warn!("Flag --tracy-headless ignorada: executavel compilado sem a feature tracy");
            return None;
        }
        let Some(executable) = resolve_tracy_capture_executable() else {
            warn!(
                "Flag --tracy-headless ignorada: {}{} nao encontrado em bin/ nem em tools/tracy/",
                CAPTURE_BINARY_NAME, EXE_SUFFIX
            );
            return None;
        };
        let output_path = resolve_output_path(cli, default_tracy_directory)?;
        let port = resolve_tracy_port();
        let interval_seconds = cli.effective_tracy_save_interval_secs();
        let process_id = std::process::id();
        let arguments = build_capture_arguments(port, interval_seconds, process_id, &output_path);

        let mut command = Command::new(&executable);
        command
            .args(&arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);

        match command.spawn() {
            Ok(child) => {
                info!(
                    "Captura Tracy sem janela iniciada (porta={}, intervalo={}s, pid={}): {}",
                    port,
                    interval_seconds,
                    process_id,
                    output_path.display()
                );
                Some(Self {
                    child,
                    output_path,
                    allow_finish_on_drop: false,
                })
            }
            Err(err) => {
                warn!(
                    "Falha ao iniciar {}: {}",
                    executable.display(),
                    err
                );
                None
            }
        }
    }

    pub(crate) fn mark_connected_phase(&mut self) {
        self.allow_finish_on_drop = true;
    }

    pub(crate) fn is_active(&self) -> bool {
        self.allow_finish_on_drop
    }

    pub(crate) fn output_path(&self) -> &Path {
        &self.output_path
    }

    pub(crate) fn stop_if_unused(&mut self) {
        if self.allow_finish_on_drop {
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for TracyCaptureSession {
    fn drop(&mut self) {
        self.stop_if_unused();
    }
}

fn resolve_tracy_port() -> u16 {
    std::env::var(TRACY_PORT_ENV_VAR)
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|&port| port != 0)
        .unwrap_or(DEFAULT_TRACY_PORT)
}

fn build_capture_arguments(
    port: u16,
    interval_seconds: u64,
    process_id: u32,
    output_path: &Path,
) -> Vec<OsString> {
    vec![
        OsString::from("-a"),
        OsString::from(DEFAULT_TRACY_ADDRESS),
        OsString::from("-p"),
        OsString::from(port.to_string()),
        OsString::from("-f"),
        OsString::from("-i"),
        OsString::from(interval_seconds.to_string()),
        OsString::from("-P"),
        OsString::from(process_id.to_string()),
        OsString::from("-o"),
        output_path.as_os_str().to_os_string(),
    ]
}

fn resolve_output_path(cli: &CliOptions, default_tracy_directory: &Path) -> Option<PathBuf> {
    let raw_path = if let Some(explicit_path) = &cli.tracy_output_path {
        let mut path = explicit_path.clone();
        if path.extension().is_none() {
            path.set_extension("tracy");
        }
        path
    } else {
        let directory = cli
            .tracy_output_dir
            .as_deref()
            .unwrap_or(default_tracy_directory);
        directory.join(format!("capture_{}.tracy", local_timestamp_name()))
    };
    let path = std::path::absolute(&raw_path).unwrap_or(raw_path);
    if let Some(parent) = path.parent()
        && let Err(err) = fs::create_dir_all(parent)
    {
        warn!(
            "Falha ao criar pasta para captura Tracy {}: {}",
            parent.display(),
            err
        );
        return None;
    }
    Some(path)
}

fn resolve_tracy_capture_executable() -> Option<PathBuf> {
    let executable_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let current_dir = std::env::current_dir().ok();
    resolve_tracy_capture_executable_from(executable_dir.as_deref(), current_dir.as_deref())
}

fn resolve_tracy_capture_executable_from(
    executable_dir: Option<&Path>,
    current_dir: Option<&Path>,
) -> Option<PathBuf> {
    let binary_name = format!("{CAPTURE_BINARY_NAME}{EXE_SUFFIX}");
    let mut candidates = Vec::new();
    if let Some(dir) = executable_dir {
        candidates.push(dir.join(&binary_name));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("tools").join("tracy").join(&binary_name));
        }
    }
    if let Some(dir) = current_dir {
        candidates.push(dir.join(&binary_name));
        candidates.push(dir.join("tools").join("tracy").join(&binary_name));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("tools").join("tracy").join(&binary_name));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_arguments_include_checkpoint_and_watch_pid() {
        let arguments = build_capture_arguments(8086, 15, 4242, Path::new("out/trace.tracy"));
        assert_eq!(
            arguments,
            [
                "-a",
                "127.0.0.1",
                "-p",
                "8086",
                "-f",
                "-i",
                "15",
                "-P",
                "4242",
                "-o",
                "out/trace.tracy",
            ]
        );
    }

    #[test]
    fn resolve_output_path_handles_default_dir_and_explicit_path() {
        let temp_root = std::env::temp_dir().join("vox_app_test_tracy_capture_output");
        let _ = fs::remove_dir_all(&temp_root);

        let default_cli = CliOptions::default();
        let default_path = resolve_output_path(&default_cli, &temp_root).expect("caminho padrao");
        assert!(default_path.starts_with(&temp_root));
        assert_eq!(default_path.extension().and_then(|ext| ext.to_str()), Some("tracy"));

        let explicit_cli = CliOptions {
            tracy_output_path: Some(temp_root.join("nested").join("session")),
            ..CliOptions::default()
        };
        let explicit_path =
            resolve_output_path(&explicit_cli, &temp_root).expect("caminho explicito");
        assert!(explicit_path.ends_with(Path::new("nested").join("session.tracy")));

        let _ = fs::remove_dir_all(&temp_root);
    }

    #[test]
    fn resolve_tracy_capture_executable_finds_local_and_tools_fallback() {
        let temp_root = std::env::temp_dir().join("vox_app_test_tracy_capture_lookup");
        let _ = fs::remove_dir_all(&temp_root);
        let bin_dir = temp_root.join("bin");
        let tools_dir = temp_root.join("tools").join("tracy");
        fs::create_dir_all(&bin_dir).expect("criar bin");
        fs::create_dir_all(&tools_dir).expect("criar tools");
        let binary_name = format!("{CAPTURE_BINARY_NAME}{EXE_SUFFIX}");
        assert_eq!(
            resolve_tracy_capture_executable_from(Some(&bin_dir), None),
            None
        );

        let fallback = tools_dir.join(&binary_name);
        fs::write(&fallback, b"").expect("criar fallback");
        assert_eq!(
            resolve_tracy_capture_executable_from(Some(&bin_dir), None),
            Some(fallback)
        );

        let local = bin_dir.join(&binary_name);
        fs::write(&local, b"").expect("criar local");
        assert_eq!(
            resolve_tracy_capture_executable_from(Some(&bin_dir), None),
            Some(local)
        );

        let _ = fs::remove_dir_all(&temp_root);
    }
}
