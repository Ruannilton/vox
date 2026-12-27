use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::format::{self, SegmentHeader};
use crate::model::{SubjectId, SubjectKind};
use crate::reader::{SubjectRecording, index_segments};

const MAXIMUM_FILE_STEM_BYTES: usize = 120;
const MAXIMUM_WORKERS: usize = 8;
const OUTPUT_BUFFER_BYTES: usize = 256 * 1024;
const SEPARATED_KINDS: [SubjectKind; 5] = [
    SubjectKind::Mob,
    SubjectKind::Entity,
    SubjectKind::Structure,
    SubjectKind::Chunk,
    SubjectKind::Vram,
];

#[derive(Default)]
pub(crate) struct SubjectPaths {
    used: HashSet<String>,
}

impl SubjectPaths {
    pub(crate) fn assign(&mut self, subject: &SubjectId, extension: &str) -> String {
        let group = subject.kind.group();
        let stem = if SEPARATED_KINDS.contains(&subject.kind) {
            format!("{group}/{}", file_stem(&subject.name))
        } else {
            group.to_owned()
        };
        let mut candidate = stem.clone();
        let mut attempt = 1;
        while !self.used.insert(candidate.to_lowercase()) {
            attempt += 1;
            candidate = format!("{stem}~{attempt}");
        }
        format!("{candidate}.{extension}")
    }
}

pub fn separate_subjects(directory: &Path) -> io::Result<u64> {
    let mut paths = SubjectPaths::default();
    let mut separated = 0;
    for kind in SEPARATED_KINDS {
        let group = kind.group();
        let grouped = directory.join(format!("{group}.{}", format::EXTENSION));
        if !grouped.is_file() {
            continue;
        }
        let mut recordings = Vec::new();
        index_segments(&grouped, &mut recordings).map_err(|error| with_path(error, &grouped))?;
        let folder = directory.join(group);
        if folder.exists() {
            fs::remove_dir_all(&folder).map_err(|error| with_path(error, &folder))?;
        }
        fs::create_dir_all(&folder).map_err(|error| with_path(error, &folder))?;
        let copies: Vec<(&SubjectRecording, PathBuf)> = recordings
            .iter()
            .map(|recording| {
                let relative = paths.assign(&recording.subject, format::EXTENSION);
                (recording, directory.join(relative))
            })
            .collect();
        copy_recordings(&grouped, &copies)?;
        fs::remove_file(&grouped).map_err(|error| with_path(error, &grouped))?;
        separated += recordings.len() as u64;
    }
    Ok(separated)
}

fn copy_recordings(grouped: &Path, copies: &[(&SubjectRecording, PathBuf)]) -> io::Result<()> {
    let next = AtomicUsize::new(0);
    let copy_until_empty = || -> io::Result<()> {
        let mut input = File::open(grouped).map_err(|error| with_path(error, grouped))?;
        let mut content = Vec::new();
        while let Some((recording, target)) = copies.get(next.fetch_add(1, Ordering::Relaxed)) {
            copy_recording(&mut input, &mut content, recording, target)
                .map_err(|error| with_path(error, target))?;
        }
        Ok(())
    };
    let worker_count = thread::available_parallelism()
        .map_or(1, |count| count.get())
        .min(MAXIMUM_WORKERS)
        .min(copies.len());
    thread::scope(|scope| {
        let workers: Vec<_> = (0..worker_count)
            .map(|_| scope.spawn(copy_until_empty))
            .collect();
        let results: Vec<io::Result<()>> = workers
            .into_iter()
            .map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| Err(io::Error::other("falha ao separar o journal")))
            })
            .collect();
        results.into_iter().collect()
    })
}

fn copy_recording(
    input: &mut File,
    content: &mut Vec<u8>,
    recording: &SubjectRecording,
    target: &Path,
) -> io::Result<()> {
    let mut output = BufWriter::with_capacity(OUTPUT_BUFFER_BYTES, File::create(target)?);
    output.write_all(&format::file_header())?;
    let mut subject = Vec::new();
    format::put_subject(&mut subject, &recording.subject);
    write_segment_header(&mut output, subject.len() as u64)?;
    output.write_all(&subject)?;
    for segment in &recording.segments {
        content.resize(segment.length as usize, 0);
        input.seek(SeekFrom::Start(segment.offset))?;
        input.read_exact(content)?;
        write_segment_header(&mut output, segment.length)?;
        output.write_all(content)?;
    }
    output.flush()
}

fn write_segment_header(output: &mut impl Write, length: u64) -> io::Result<()> {
    output.write_all(&format::segment_header(SegmentHeader {
        subject_number: 0,
        length: length as u32,
    }))
}

fn file_stem(name: &str) -> String {
    let mut stem = String::with_capacity(name.len());
    for character in name.chars() {
        if stem.len() + character.len_utf8() > MAXIMUM_FILE_STEM_BYTES {
            break;
        }
        let invalid = character.is_control() || "<>:\"/\\|?*".contains(character);
        stem.push(if invalid { '_' } else { character });
    }
    stem.truncate(stem.trim_end_matches(['.', ' ']).len());
    let device = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let numbered_device = device.len() == 4
        && (device.starts_with("COM") || device.starts_with("LPT"))
        && device.ends_with(|character: char| character.is_ascii_digit());
    if stem.is_empty() || numbered_device || ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str())
    {
        stem.insert(0, '_');
    }
    stem
}

fn with_path(error: io::Error, path: &Path) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}
