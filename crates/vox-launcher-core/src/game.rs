use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime};

use crate::error::LauncherError;
use crate::files::{io_error, write_atomic};
use crate::paths::LauncherPaths;
use crate::profile::is_single_directory_name;

const LOG_TAIL_LINES: usize = 20;
const LOG_TAIL_BYTES: u64 = 64 * 1024;
const FILE_TIME_TOLERANCE: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameLaunchOptions {
    pub slug: String,
    pub record_events: bool,
    pub world: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameStatus {
    Running,
    Finished,
    Failed {
        code: Option<i32>,
        log_tail: Vec<String>,
    },
}

#[derive(Debug)]
pub struct GameSession {
    paths: LauncherPaths,
    slug: String,
    world: Option<String>,
    child: Child,
    started: SystemTime,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StudioRequest {
    NewMod,
    Open(PathBuf),
}

impl GameSession {
    pub fn start(
        paths: &LauncherPaths,
        options: &GameLaunchOptions,
    ) -> Result<Self, LauncherError> {
        let executable = paths.game_executable();
        if !executable.is_file() {
            return Err(LauncherError::ToolMissing { path: executable });
        }
        ensure_profile_config(paths, &options.slug)?;
        if let Some(world) = &options.world
            && (!is_single_directory_name(world)
                || !paths.world_directory(&options.slug, world).is_dir())
        {
            return Err(LauncherError::WorldNotFound {
                folder: world.clone(),
            });
        }
        let started = SystemTime::now();
        let child = Command::new(&executable)
            .args(game_arguments(paths, options))
            .current_dir(paths.root())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(io_error(&executable))?;
        Ok(Self {
            paths: paths.clone(),
            slug: options.slug.clone(),
            world: options.world.clone(),
            child,
            started,
        })
    }

    pub fn poll(&mut self) -> Result<GameStatus, LauncherError> {
        let status = self
            .child
            .try_wait()
            .map_err(io_error(&self.paths.game_executable()))?;
        Ok(match status {
            None => GameStatus::Running,
            Some(status) if status.success() => GameStatus::Finished,
            Some(status) => GameStatus::Failed {
                code: status.code(),
                log_tail: log_tail(&self.paths, self.started),
            },
        })
    }

    pub fn slug(&self) -> &str {
        &self.slug
    }

    pub fn world(&self) -> Option<&str> {
        self.world.as_deref()
    }
}

pub fn game_arguments(paths: &LauncherPaths, options: &GameLaunchOptions) -> Vec<OsString> {
    let slug = options.slug.as_str();
    let _ = ensure_profile_config(paths, slug);
    let mut arguments = vec![
        OsString::from("--config"),
        paths.profile_config(slug).into_os_string(),
        OsString::from("--pack"),
        paths.profile_pack(slug).into_os_string(),
    ];
    if !options.record_events {
        arguments.push(OsString::from("--no-record"));
    }
    if let Some(world) = &options.world {
        arguments.push(OsString::from("--save"));
        arguments.push(paths.world_directory(slug, world).into_os_string());
    }
    arguments
}

pub fn start_studio(paths: &LauncherPaths, request: StudioRequest) -> Result<(), LauncherError> {
    let executable = paths.studio_executable();
    if !executable.is_file() {
        return Err(LauncherError::ToolMissing { path: executable });
    }
    let mut child = Command::new(&executable)
        .args(studio_arguments(paths, request))
        .current_dir(paths.root())
        .stdin(Stdio::null())
        .spawn()
        .map_err(io_error(&executable))?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub(crate) fn ensure_profile_config(
    paths: &LauncherPaths,
    slug: &str,
) -> Result<(), LauncherError> {
    let config = paths.profile_config(slug);
    if config.exists() {
        return Ok(());
    }
    write_atomic(&config, b"")
}

fn studio_arguments(paths: &LauncherPaths, request: StudioRequest) -> Vec<OsString> {
    let library = [
        OsString::from("--library"),
        paths.mods_directory().into_os_string(),
    ];
    match request {
        StudioRequest::NewMod => {
            let mut arguments = vec![OsString::from("--new")];
            arguments.extend(library);
            arguments
        }
        StudioRequest::Open(path) => {
            let mut arguments = library.to_vec();
            arguments.push(path.into_os_string());
            arguments
        }
    }
}

fn log_tail(paths: &LauncherPaths, started: SystemTime) -> Vec<String> {
    let earliest = started.checked_sub(FILE_TIME_TOLERANCE).unwrap_or(started);
    let Ok(versions) = fs::read_dir(paths.debug_directory()) else {
        return Vec::new();
    };
    let newest = versions
        .filter_map(Result::ok)
        .filter_map(|version| {
            let log = version.path().join("log.txt");
            let modified = fs::metadata(&log).ok()?.modified().ok()?;
            (modified >= earliest).then_some((modified, log))
        })
        .max();
    let Some((_, log)) = newest else {
        return Vec::new();
    };
    let Ok(mut file) = File::open(log) else {
        return Vec::new();
    };
    let length = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    let offset = length.saturating_sub(LOG_TAIL_BYTES);
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(offset)).is_err()
        || file.take(LOG_TAIL_BYTES).read_to_end(&mut bytes).is_err()
    {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    if offset > 0 && lines.len() > 1 {
        lines.remove(0);
    }
    let first = lines.len().saturating_sub(LOG_TAIL_LINES);
    lines[first..].iter().map(|line| line.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_support::TemporaryDirectory;

    #[test]
    fn launcher_game_arguments_use_profile_files() {
        let directory = TemporaryDirectory::new("game-arguments");
        let paths = directory.paths();
        let options = |record_events, world: Option<&str>| GameLaunchOptions {
            slug: "teste".to_string(),
            record_events,
            world: world.map(str::to_string),
        };
        let arguments = game_arguments(&paths, &options(false, None));
        assert_eq!(arguments[1], paths.profile_config("teste").into_os_string());
        assert_eq!(arguments[3], paths.profile_pack("teste").into_os_string());
        assert_eq!(arguments[4], OsString::from("--no-record"));
        assert!(paths.profile_config("teste").is_file());
        assert_eq!(game_arguments(&paths, &options(true, None)).len(), 4);
        let arguments = game_arguments(&paths, &options(true, Some("ilha")));
        assert_eq!(arguments[4], OsString::from("--save"));
        let world = PathBuf::from(&arguments[5]);
        assert!(world.is_absolute());
        assert_eq!(world, paths.world_directory("teste", "ilha"));
    }

    #[test]
    fn launcher_game_studio_arguments() {
        let directory = TemporaryDirectory::new("game-studio");
        let paths = directory.paths();
        let new_mod = studio_arguments(&paths, StudioRequest::NewMod);
        assert_eq!(new_mod[0], OsString::from("--new"));
        assert_eq!(new_mod.len(), 3);
        let open = studio_arguments(&paths, StudioRequest::Open(PathBuf::from("demo.vmod")));
        assert_eq!(open[2], OsString::from("demo.vmod"));
    }

    #[cfg(unix)]
    fn run_to_end(paths: &LauncherPaths) -> GameStatus {
        let options = GameLaunchOptions {
            slug: "teste".to_string(),
            record_events: false,
            world: None,
        };
        let mut session = GameSession::start(paths, &options).expect("iniciar");
        assert_eq!(session.slug(), "teste");
        loop {
            match session.poll().expect("acompanhar") {
                GameStatus::Running => thread::sleep(Duration::from_millis(10)),
                status => return status,
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn launcher_game_failure_returns_log_tail() {
        let directory = TemporaryDirectory::new("game-failure");
        let paths = directory.paths();
        crate::files::test_support::write_script(
            &paths.game_executable(),
            "mkdir -p debug/1\nseq 1 30 > debug/1/log.txt\nexit 3",
        );
        let GameStatus::Failed { code, log_tail } = run_to_end(&paths) else {
            panic!("o jogo deveria falhar");
        };
        assert_eq!(code, Some(3));
        assert_eq!(log_tail.len(), 20);
        assert_eq!(log_tail[19], "30");
    }

    #[cfg(unix)]
    #[test]
    fn launcher_game_ignores_log_from_earlier_session() {
        let directory = TemporaryDirectory::new("game-stale");
        let paths = directory.paths();
        let version = paths.debug_directory().join("1");
        fs::create_dir_all(&version).expect("criar pasta");
        fs::write(version.join("log.txt"), "antigo").expect("gravar");
        File::options()
            .write(true)
            .open(version.join("log.txt"))
            .expect("abrir")
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .expect("datar");
        crate::files::test_support::write_script(&paths.game_executable(), "exit 1");
        assert_eq!(
            run_to_end(&paths),
            GameStatus::Failed {
                code: Some(1),
                log_tail: Vec::new(),
            }
        );
    }
}
