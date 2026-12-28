use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime};

use crate::error::LauncherError;
use crate::files::{io_error, write_atomic};
use crate::launch::LaunchSettings;
use crate::paths::LauncherPaths;
use crate::profile::is_single_directory_name;
use crate::worlds::WorldLocation;

const LOG_TAIL_LINES: usize = 20;
const LOG_TAIL_BYTES: u64 = 64 * 1024;
const FILE_TIME_TOLERANCE: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameLaunchOptions {
    pub worlds: WorldLocation,
    pub launch: LaunchSettings,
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
    executable: PathBuf,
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
        let executable = paths.game_executable(options.launch.build);
        if !executable.is_file() {
            return Err(LauncherError::ToolMissing { path: executable });
        }
        let slug = options.worlds.slug();
        ensure_profile_config(paths, slug)?;
        if let Some(world) = &options.world
            && (!is_single_directory_name(world) || !options.worlds.world_directory(world).is_dir())
        {
            return Err(LauncherError::WorldNotFound {
                folder: world.clone(),
            });
        }
        if options.launch.tracy_enabled() && !options.launch.tracy_headless_enabled() {
            open_tracy_profiler(paths);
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
            executable,
            slug: slug.to_string(),
            world: options.world.clone(),
            child,
            started,
        })
    }

    pub fn poll(&mut self) -> Result<GameStatus, LauncherError> {
        let status = self.child.try_wait().map_err(io_error(&self.executable))?;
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
    let slug = options.worlds.slug();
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
    arguments.extend(options.launch.arguments());
    if let Some(world) = &options.world {
        arguments.push(OsString::from("--save"));
        arguments.push(options.worlds.world_directory(world).into_os_string());
    }
    arguments.push(OsString::from("--measure-performance"));
    arguments.push(
        paths
            .measurements_file(options.launch.build)
            .into_os_string(),
    );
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

fn open_tracy_profiler(paths: &LauncherPaths) {
    let Some(profiler) = paths.tracy_profiler() else {
        return;
    };
    let working_directory = profiler.parent().unwrap_or_else(|| paths.root());
    if let Ok(mut child) = Command::new(&profiler)
        .current_dir(working_directory)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        thread::spawn(move || {
            let _ = child.wait();
        });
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
    use crate::launch::{FlagValue, GameBuild};

    #[test]
    fn launcher_game_arguments_use_profile_files() {
        let directory = TemporaryDirectory::new("game-arguments");
        let paths = directory.paths();
        let options = |record_events, world: Option<&str>| GameLaunchOptions {
            worlds: WorldLocation::profile_default(&paths, "teste"),
            launch: LaunchSettings::default(),
            record_events,
            world: world.map(str::to_string),
        };
        let arguments = game_arguments(&paths, &options(false, None));
        assert_eq!(arguments[1], paths.profile_config("teste").into_os_string());
        assert_eq!(arguments[3], paths.profile_pack("teste").into_os_string());
        assert_eq!(arguments[4], OsString::from("--no-record"));
        assert!(paths.profile_config("teste").is_file());
        let arguments = game_arguments(&paths, &options(true, None));
        assert_eq!(
            arguments[4..],
            [
                OsString::from("--measure-performance"),
                paths
                    .measurements_file(GameBuild::Standard)
                    .into_os_string(),
            ]
        );
        let arguments = game_arguments(&paths, &options(true, Some("ilha")));
        assert_eq!(arguments[4], OsString::from("--save"));
        let world = PathBuf::from(&arguments[5]);
        assert!(world.is_absolute());
        assert_eq!(world, paths.profile_saves_directory("teste").join("ilha"));
    }

    #[test]
    fn launcher_game_arguments_add_profile_flags_before_the_world() {
        let directory = TemporaryDirectory::new("game-flags");
        let paths = directory.paths();
        let mut launch = LaunchSettings {
            build: GameBuild::Debug,
            ..LaunchSettings::default()
        };
        for flag in ["--validation", "--journal"] {
            launch
                .flags
                .insert(flag.to_string(), FlagValue::Enabled(true));
        }
        let options = GameLaunchOptions {
            worlds: WorldLocation::profile_default(&paths, "teste"),
            launch,
            record_events: true,
            world: Some("ilha".to_string()),
        };
        let arguments = game_arguments(&paths, &options);
        assert_eq!(arguments[4..7], ["--validation", "--journal", "--save"]);
        assert_eq!(
            arguments.last(),
            Some(&paths.measurements_file(GameBuild::Debug).into_os_string())
        );
        assert!(matches!(
            GameSession::start(&paths, &options),
            Err(LauncherError::ToolMissing { path }) if path == paths.game_executable(GameBuild::Debug)
        ));
    }

    #[test]
    fn launcher_game_tracy_argument_and_profiler_lookup() {
        let directory = TemporaryDirectory::new("game-tracy");
        let root = directory.path().join("bin");
        fs::create_dir_all(&root).expect("criar pasta bin");
        let paths = LauncherPaths::new(root.clone());
        let options = |build| {
            let mut launch = LaunchSettings {
                build,
                ..LaunchSettings::default()
            };
            launch
                .flags
                .insert("--tracy".to_string(), FlagValue::Enabled(true));
            GameLaunchOptions {
                worlds: WorldLocation::profile_default(&paths, "teste"),
                launch,
                record_events: true,
                world: None,
            }
        };
        assert!(
            game_arguments(&paths, &options(GameBuild::Debug))
                .contains(&OsString::from("--tracy"))
        );
        assert!(
            !game_arguments(&paths, &options(GameBuild::Standard))
                .contains(&OsString::from("--tracy"))
        );
        assert_eq!(paths.tracy_profiler(), None);

        let fallback = directory
            .path()
            .join("tools")
            .join("tracy")
            .join(format!("tracy-profiler{}", std::env::consts::EXE_SUFFIX));
        fs::create_dir_all(fallback.parent().expect("pasta tools/tracy")).expect("criar pasta");
        fs::write(&fallback, b"").expect("gravar fallback");
        assert_eq!(paths.tracy_profiler(), Some(fallback));

        let local = root.join(format!("tracy-profiler{}", std::env::consts::EXE_SUFFIX));
        fs::write(&local, b"").expect("gravar local");
        assert_eq!(paths.tracy_profiler(), Some(local));

        assert_eq!(paths.tracy_capture(), None);
        let capture_fallback = directory
            .path()
            .join("tools")
            .join("tracy")
            .join(format!("tracy-capture{}", std::env::consts::EXE_SUFFIX));
        fs::write(&capture_fallback, b"").expect("gravar fallback capture");
        assert_eq!(paths.tracy_capture(), Some(capture_fallback));
        let capture_local = root.join(format!("tracy-capture{}", std::env::consts::EXE_SUFFIX));
        fs::write(&capture_local, b"").expect("gravar local capture");
        assert_eq!(paths.tracy_capture(), Some(capture_local));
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
            worlds: WorldLocation::profile_default(paths, "teste"),
            launch: LaunchSettings::default(),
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
            &paths.game_executable(GameBuild::Standard),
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
        let executable = paths.game_executable(GameBuild::Standard);
        crate::files::test_support::write_script(&executable, "exit 1");
        assert_eq!(
            run_to_end(&paths),
            GameStatus::Failed {
                code: Some(1),
                log_tail: Vec::new(),
            }
        );
    }
}
