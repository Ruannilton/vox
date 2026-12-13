use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugPaths {
    pub version_directory: PathBuf,
    pub log_path: PathBuf,
    pub telemetry_directory: PathBuf,
    pub events_directory: PathBuf,
    pub tracy_directory: PathBuf,
}

impl DebugPaths {
    pub fn init(version: &str) -> io::Result<Self> {
        Self::init_under(Path::new("."), version)
    }

    pub fn init_under(base_directory: &Path, version: &str) -> io::Result<Self> {
        let version_directory = base_directory.join("debug").join(version);
        let telemetry_directory = version_directory.join("telemetry");
        let events_directory = version_directory.join("events");
        let tracy_directory = version_directory.join("tracy");
        let log_path = version_directory.join("log.txt");

        fs::create_dir_all(&telemetry_directory)?;
        fs::create_dir_all(&events_directory)?;
        fs::create_dir_all(&tracy_directory)?;

        Ok(Self {
            version_directory,
            log_path,
            telemetry_directory,
            events_directory,
            tracy_directory,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_paths_creates_expected_subdirectories() {
        let temp_root = std::env::temp_dir().join("vox_engine_test_debug_paths");
        let _ = fs::remove_dir_all(&temp_root);
        let paths =
            DebugPaths::init_under(&temp_root, "0.1.61").expect("init_under deve funcionar");
        assert!(paths.telemetry_directory.is_dir());
        assert!(paths.events_directory.is_dir());
        assert!(paths.tracy_directory.is_dir());
        assert_eq!(
            paths.log_path,
            temp_root.join("debug").join("0.1.61").join("log.txt")
        );
        let _ = fs::remove_dir_all(&temp_root);
    }
}
