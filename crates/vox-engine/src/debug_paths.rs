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

#[derive(Clone, Copy, Default)]
struct LocalTime {
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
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

pub fn local_timestamp_name() -> String {
    let time = local_time();
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        time.year, time.month, time.day, time.hour, time.minute, time.second
    )
}

#[cfg(windows)]
fn local_time() -> LocalTime {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTimeFields {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(system_time: *mut SystemTimeFields);
    }

    let mut system_time = SystemTimeFields::default();
    unsafe { GetLocalTime(&mut system_time) };
    LocalTime {
        year: u32::from(system_time.year),
        month: u32::from(system_time.month),
        day: u32::from(system_time.day),
        hour: u32::from(system_time.hour),
        minute: u32::from(system_time.minute),
        second: u32::from(system_time.second),
    }
}

#[cfg(unix)]
fn local_time() -> LocalTime {
    #[repr(C)]
    struct CalendarTime {
        second: i32,
        minute: i32,
        hour: i32,
        day_of_month: i32,
        month: i32,
        years_since_1900: i32,
        day_of_week: i32,
        day_of_year: i32,
        daylight_saving: i32,
        offset_seconds: std::ffi::c_long,
        zone_name: *const std::ffi::c_char,
    }

    unsafe extern "C" {
        fn localtime_r(
            seconds: *const std::ffi::c_long,
            result: *mut CalendarTime,
        ) -> *mut CalendarTime;
    }

    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs()) as std::ffi::c_long;
    let mut calendar = CalendarTime {
        second: 0,
        minute: 0,
        hour: 0,
        day_of_month: 0,
        month: 0,
        years_since_1900: 0,
        day_of_week: 0,
        day_of_year: 0,
        daylight_saving: 0,
        offset_seconds: 0,
        zone_name: std::ptr::null(),
    };
    if unsafe { localtime_r(&seconds, &mut calendar) }.is_null() {
        return LocalTime::default();
    }
    LocalTime {
        year: (calendar.years_since_1900 + 1900) as u32,
        month: (calendar.month + 1) as u32,
        day: calendar.day_of_month as u32,
        hour: calendar.hour as u32,
        minute: calendar.minute as u32,
        second: calendar.second as u32,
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

    #[test]
    fn timestamp_name_has_date_and_time() {
        let name = local_timestamp_name();
        assert_eq!(name.len(), 15);
        assert_eq!(name.as_bytes()[8], b'_');
    }
}
