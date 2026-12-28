use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};

use crate::launch::GameBuild;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LauncherPaths {
    root: PathBuf,
}

impl LauncherPaths {
    pub fn new(root: PathBuf) -> Self {
        let root = std::path::absolute(&root).unwrap_or(root);
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn mods_directory(&self) -> PathBuf {
        self.root.join("mods")
    }

    pub fn profiles_directory(&self) -> PathBuf {
        self.root.join("profiles")
    }

    pub fn profile_directory(&self, slug: &str) -> PathBuf {
        self.profiles_directory().join(slug)
    }

    pub fn profile_file(&self, slug: &str) -> PathBuf {
        self.profile_directory(slug).join("profile.json")
    }

    pub fn profile_config(&self, slug: &str) -> PathBuf {
        self.profile_directory(slug).join("vox.ini")
    }

    pub fn profile_pack(&self, slug: &str) -> PathBuf {
        self.profile_directory(slug).join("game.vpack")
    }

    pub fn profile_idmap(&self, slug: &str) -> PathBuf {
        self.profile_directory(slug).join("game.idmap.json")
    }

    pub fn profile_build(&self, slug: &str) -> PathBuf {
        self.profile_directory(slug).join("build.json")
    }

    pub fn profile_saves_directory(&self, slug: &str) -> PathBuf {
        self.profile_directory(slug).join("saves")
    }

    pub fn preferences_file(&self) -> PathBuf {
        self.root.join("launcher.json")
    }

    pub fn default_config(&self) -> PathBuf {
        self.root.join("vox.ini")
    }

    pub fn pack_tool(&self) -> PathBuf {
        self.executable("vox-pack")
    }

    pub fn game_executable(&self, build: GameBuild) -> PathBuf {
        self.executable(match build {
            GameBuild::Standard => "vox",
            GameBuild::Debug => "vox-debug",
        })
    }

    pub fn measurements_file(&self, build: GameBuild) -> PathBuf {
        self.root.join("measurements").join(match build {
            GameBuild::Standard => "vox.json",
            GameBuild::Debug => "vox-debug.json",
        })
    }

    pub fn studio_executable(&self) -> PathBuf {
        self.executable("vox-mod-studio")
    }

    pub fn tracy_profiler(&self) -> Option<PathBuf> {
        let local = self.executable("tracy-profiler");
        if local.is_file() {
            return Some(local);
        }
        let tool = self.root.parent().map(|parent| {
            parent
                .join("tools")
                .join("tracy")
                .join(format!("tracy-profiler{EXE_SUFFIX}"))
        })?;
        tool.is_file().then_some(tool)
    }

    pub fn tracy_capture(&self) -> Option<PathBuf> {
        let local = self.executable("tracy-capture");
        if local.is_file() {
            return Some(local);
        }
        let tool = self.root.parent().map(|parent| {
            parent
                .join("tools")
                .join("tracy")
                .join(format!("tracy-capture{EXE_SUFFIX}"))
        })?;
        tool.is_file().then_some(tool)
    }

    pub fn debug_directory(&self) -> PathBuf {
        self.root.join("debug")
    }

    fn executable(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}{EXE_SUFFIX}"))
    }
}
