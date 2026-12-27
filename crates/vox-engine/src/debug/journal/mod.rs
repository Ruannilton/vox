mod fields;

pub(crate) mod ecs_capture;
pub(crate) mod fluid_capture;
pub mod vram_capture;
pub(crate) mod world_capture;

use std::borrow::Cow;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bevy_ecs::prelude::World;
use parking_lot::Mutex;
use vox_journal::{
    JournalChange, JournalFields, JournalOptions, JournalSource, JournalValue, JournalWriter,
    SubjectId, SubjectKind,
};

use crate::cli::CliOptions;
use crate::config::Config;
use crate::voxel_assets::VoxelAssets;

const QUEUE_BUDGET_BYTES: usize = 256 * 1024 * 1024;
const FLUSH_INTERVAL: Duration = Duration::from_millis(250);
const DEFAULT_VRAM_BUDGET_MIB: u64 = 64;

static SESSION: OnceLock<JournalSession> = OnceLock::new();

pub struct JournalSession {
    writer: JournalWriter,
    directory: PathBuf,
    vram_budget_mib: u64,
    tick: AtomicU64,
    ecs_memory: Mutex<ecs_capture::EcsMemory>,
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

impl JournalSession {
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn vram_budget_mib(&self) -> u64 {
        self.vram_budget_mib
    }

    pub fn current_tick(&self) -> u64 {
        self.tick.load(Ordering::Acquire)
    }
}

pub fn start(
    cli: &CliOptions,
    config: &Config,
    version: &str,
    version_directory: &Path,
) -> io::Result<&'static JournalSession> {
    if let Some(session) = SESSION.get() {
        return Ok(session);
    }
    let _zone = vox_tracy::zone_span("journal_session");
    let directory = cli.journal_directory.clone().unwrap_or_else(|| {
        version_directory
            .join("journal")
            .join(local_timestamp_name())
    });
    let writer = JournalWriter::start(JournalOptions {
        directory: directory.clone(),
        queue_budget_bytes: QUEUE_BUDGET_BYTES,
        flush_interval: FLUSH_INTERVAL,
    })?;
    let session = SESSION.get_or_init(|| JournalSession {
        writer,
        directory,
        vram_budget_mib: cli.journal_vram_mib.unwrap_or(DEFAULT_VRAM_BUDGET_MIB),
        tick: AtomicU64::new(0),
        ecs_memory: Mutex::new(ecs_capture::EcsMemory::default()),
    });

    let mut fields = session_fields(cli, version, version_directory);
    fields.extend(config_fields(config));
    submit_session(session, fields);
    Ok(session)
}

pub fn active() -> Option<&'static JournalSession> {
    SESSION.get()
}

pub(crate) fn set_current_tick(tick: u64) {
    if let Some(session) = active() {
        session.tick.store(tick, Ordering::Release);
    }
}

pub fn record_loaded_content(config: &Config, assets: &VoxelAssets) {
    let Some(session) = active() else {
        return;
    };
    let _zone = vox_tracy::zone_span("journal_session");
    let mut fields = config_fields(config);
    let names = |prefix: &str, names: Vec<&str>| -> JournalFields {
        names
            .into_iter()
            .enumerate()
            .filter(|(_, name)| !name.is_empty())
            .map(|(index, name)| {
                (
                    Cow::Owned(format!("{prefix}.{index}")),
                    JournalValue::from(name),
                )
            })
            .collect()
    };
    fields.extend(names(
        "block_name",
        assets.block_names.iter().map(String::as_str).collect(),
    ));
    fields.extend(names(
        "mob_species",
        assets
            .mob_species
            .iter()
            .map(|species| species.species_name.as_str())
            .collect(),
    ));
    fields.extend(names(
        "structure_name",
        assets.structure_names.iter().map(String::as_str).collect(),
    ));
    submit_session(session, fields);
}

pub fn capture_final_state(world: &mut World) {
    ecs_capture::capture_fixed_tick(world);
}

pub fn finish() {
    let Some(session) = active() else {
        return;
    };
    tracing::info!(
        "Encerrando o journal; separar os arquivos por sujeito pode levar alguns segundos"
    );
    let summary = session.writer.finish();
    if let Some(error) = &summary.separation_error {
        tracing::warn!(
            "Journal completo, mas sem um arquivo por sujeito ({error}); use `vox journal separate`"
        );
    }
    match summary.error {
        Some(error) => tracing::error!("Journal interrompido por erro de gravacao: {error}"),
        None => tracing::info!(
            "Journal encerrado: {} registros, {} bytes, {} sujeitos",
            summary.records,
            summary.bytes_written,
            summary.subjects
        ),
    }
}

fn submit_session(session: &JournalSession, fields: JournalFields) {
    session.writer.submit(
        SubjectId::new(SubjectKind::Session, "session"),
        JournalSource::Main,
        session.current_tick(),
        JournalChange::Update(fields),
    );
}

fn session_fields(cli: &CliOptions, version: &str, version_directory: &Path) -> JournalFields {
    let recording = if cli.record_enabled {
        cli.record_path
            .clone()
            .unwrap_or_else(|| {
                version_directory
                    .join("events")
                    .join(format!("events_{}.jsonl", std::process::id()))
            })
            .display()
            .to_string()
    } else {
        String::new()
    };
    let replay = cli
        .replay_path
        .as_ref()
        .map_or_else(String::new, |path| path.display().to_string());
    fields::text_fields([
        ("version".to_owned(), version.to_owned()),
        (
            "command_line".to_owned(),
            std::env::args_os()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" "),
        ),
        ("replay".to_owned(), replay),
        ("event_recording".to_owned(), recording),
    ])
}

fn config_fields(config: &Config) -> JournalFields {
    debug_dump_fields("config", &format!("{config:#?}"))
}

fn debug_dump_fields(root: &str, dump: &str) -> JournalFields {
    let mut entries = Vec::new();
    let mut path: Vec<(String, usize)> = vec![(root.to_owned(), 0)];
    for line in dump.lines().skip(1) {
        let line = line.trim().trim_end_matches(',');
        if line.starts_with(['}', ']', ')']) {
            if path.len() > 1 {
                path.pop();
            }
            continue;
        }
        let named = line
            .split_once(": ")
            .filter(|(name, _)| {
                name.chars()
                    .all(|character| character.is_alphanumeric() || character == '_')
            })
            .map(|(name, value)| (name.to_owned(), value));
        let (name, value) = match named {
            Some(pair) => pair,
            None => {
                let Some(parent) = path.last_mut() else {
                    continue;
                };
                let index = parent.1;
                parent.1 += 1;
                (index.to_string(), line)
            }
        };
        if value.ends_with(['{', '[', '(']) {
            path.push((name, 0));
            continue;
        }
        let mut full_name = String::new();
        for (segment, _) in &path {
            full_name.push_str(segment);
            full_name.push('.');
        }
        full_name.push_str(&name);
        entries.push((full_name, value.to_owned()));
    }
    fields::text_fields(entries)
}

fn local_timestamp_name() -> String {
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
mod test_support {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use vox_journal::{
        JournalOptions, JournalReader, JournalRecord, JournalValue, JournalWriter, RecordKind,
        SubjectId,
    };

    static NEXT_RECORDING: AtomicU64 = AtomicU64::new(0);

    pub(crate) struct Recording {
        directory: PathBuf,
        pub(crate) writer: JournalWriter,
    }

    impl Recording {
        pub(crate) fn start(label: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "vox_engine_journal_{label}_{}_{}",
                std::process::id(),
                NEXT_RECORDING.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&directory);
            let writer = JournalWriter::start(JournalOptions {
                directory: directory.clone(),
                queue_budget_bytes: super::QUEUE_BUDGET_BYTES,
                flush_interval: super::FLUSH_INTERVAL,
            })
            .expect("escritor do journal");
            Self { directory, writer }
        }

        pub(crate) fn reader(&self) -> JournalReader {
            let summary = self.writer.finish();
            assert_eq!(summary.error, None);
            JournalReader::open(&self.directory).expect("leitura do journal")
        }
    }

    impl Drop for Recording {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }

    pub(crate) fn state(
        reader: &JournalReader,
        subject: &SubjectId,
        tick: u64,
    ) -> Option<BTreeMap<String, JournalValue>> {
        reader.state_at(subject, tick).expect("estado do sujeito")
    }

    pub(crate) fn records(reader: &JournalReader, subject: &SubjectId) -> Vec<JournalRecord> {
        reader
            .read_records()
            .expect("registros")
            .into_iter()
            .filter(|record| record.subject == *subject)
            .collect()
    }

    pub(crate) fn event_names(reader: &JournalReader, subject: &SubjectId) -> Vec<String> {
        records(reader, subject)
            .into_iter()
            .filter_map(|record| match record.kind {
                RecordKind::Event { name, .. } => Some(name),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_dump_becomes_dotted_fields() {
        #[allow(dead_code)]
        #[derive(Debug)]
        struct Inner {
            enabled: bool,
            sizes: [u32; 2],
        }
        #[allow(dead_code)]
        #[derive(Debug)]
        struct Outer {
            name: String,
            inner: Inner,
        }
        let value = Outer {
            name: "a: b".to_owned(),
            inner: Inner {
                enabled: true,
                sizes: [4, 8],
            },
        };
        let fields = debug_dump_fields("config", &format!("{value:#?}"));
        let text: Vec<(String, JournalValue)> = fields
            .into_iter()
            .map(|(name, value)| (name.into_owned(), value))
            .collect();
        assert_eq!(
            text,
            vec![
                ("config.name".to_owned(), JournalValue::from("\"a: b\"")),
                (
                    "config.inner.enabled".to_owned(),
                    JournalValue::from("true")
                ),
                ("config.inner.sizes.0".to_owned(), JournalValue::from("4")),
                ("config.inner.sizes.1".to_owned(), JournalValue::from("8")),
            ]
        );
    }

    #[test]
    fn timestamp_name_has_date_and_time() {
        let name = local_timestamp_name();
        assert_eq!(name.len(), 15);
        assert_eq!(name.as_bytes()[8], b'_');
    }
}
