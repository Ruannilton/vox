use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::format::{self, DataRecord, Decoder, FieldDefinition, Payload, Range, RecordMeta};
use crate::model::{
    ArrayLayout, ElementKind, JournalArray, JournalSource, JournalValue, SubjectId, SubjectKind,
};

const READ_CHUNK_BYTES: usize = 16 * 1024;
const RETAINED_BUFFER_BYTES: usize = 64 * 1024;
const SUBJECT_HEADER_LIMIT_BYTES: usize = 64 * 1024;
const TRUNCATED_FILE: &str = "arquivo truncado";
const BLOCK_NAME_PREFIX: &str = "block_name.";

#[derive(Clone, Debug, PartialEq)]
pub struct JournalRecord {
    pub subject: SubjectId,
    pub sequence: u64,
    pub tick: u64,
    pub micros: u64,
    pub source: JournalSource,
    pub kind: RecordKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecordKind {
    Update(Vec<FieldChange>),
    Event {
        name: String,
        fields: Vec<(String, JournalValue)>,
    },
    ClearFields {
        prefix: String,
        removed: Vec<String>,
    },
    Removed {
        removed: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldChange {
    pub name: String,
    pub delta: FieldDelta,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldDelta {
    Value {
        previous: Option<JournalValue>,
        current: JournalValue,
    },
    Array(ArrayDelta),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayDelta {
    pub created: bool,
    pub element: ElementKind,
    pub components: u8,
    pub layout: ArrayLayout,
    pub total_bytes: u64,
    pub ranges: Vec<ArrayRange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayRange {
    pub offset: u64,
    pub previous: Vec<u8>,
    pub current: Vec<u8>,
}

pub struct JournalReader {
    recordings: Vec<SubjectRecording>,
    block_names: HashMap<u64, String>,
    warnings: RefCell<BTreeSet<String>>,
}

pub struct RecordStream<'a> {
    reader: &'a JournalReader,
    sources: Vec<SubjectStream>,
    queue: BinaryHeap<Reverse<(u64, usize)>>,
    failure: Option<io::Error>,
}

#[derive(Default)]
pub(crate) struct SubjectSummary {
    pub(crate) records: u64,
    pub(crate) first_tick: Option<u64>,
    pub(crate) last_tick: Option<u64>,
    pub(crate) bytes: u64,
}

pub(crate) struct SubjectRecording {
    pub(crate) subject: SubjectId,
    pub(crate) segments: Vec<Segment>,
    path: Arc<Path>,
}

#[derive(Clone, Copy)]
pub(crate) struct Segment {
    pub(crate) offset: u64,
    pub(crate) length: u64,
}

struct SubjectStream {
    subject: SubjectId,
    cursor: RecordingCursor,
    replay: Replay,
    pending: Option<PendingRecord>,
}

struct RecordingCursor {
    label: String,
    path: Arc<Path>,
    segments: VecDeque<Segment>,
    buffer: Vec<u8>,
    consumed: usize,
    ended: bool,
}

#[derive(Default)]
struct Replay {
    definitions: HashMap<u64, FieldDefinition>,
    fields: BTreeMap<String, JournalValue>,
    present: bool,
}

struct PendingRecord {
    record_type: u8,
    meta: RecordMeta,
    length: usize,
}

impl JournalReader {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let is_directory = fs::metadata(path)
            .map_err(|error| with_path(error, path))?
            .is_dir();
        let paths = if is_directory {
            journal_files(path)?
        } else {
            vec![path.to_path_buf()]
        };
        let mut reader = Self {
            recordings: Vec::new(),
            block_names: HashMap::new(),
            warnings: RefCell::new(BTreeSet::new()),
        };
        for file_path in paths {
            let recordings = reader.index_file(&file_path);
            reader.recordings.extend(recordings);
        }
        if reader.recordings.is_empty() {
            let details: String = reader
                .warnings()
                .iter()
                .map(|warning| format!("\n  {warning}"))
                .collect();
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("nenhum journal legível em {}{details}", path.display()),
            ));
        }
        reader
            .recordings
            .sort_by(|left, right| left.subject.cmp(&right.subject));
        reader.load_block_names(path)?;
        Ok(reader)
    }

    pub fn subjects(&self) -> Vec<SubjectId> {
        self.recordings
            .iter()
            .map(|recording| recording.subject.clone())
            .collect()
    }

    pub fn records(&self) -> RecordStream<'_> {
        self.stream(0..self.recordings.len())
    }

    pub fn read_records(&self) -> io::Result<Vec<JournalRecord>> {
        self.records().collect()
    }

    pub fn state_at(
        &self,
        subject: &SubjectId,
        tick: u64,
    ) -> io::Result<Option<BTreeMap<String, JournalValue>>> {
        let Ok(index) = self
            .recordings
            .binary_search_by(|recording| recording.subject.cmp(subject))
        else {
            return Ok(None);
        };
        let mut cursor = RecordingCursor::new(&self.recordings[index]);
        let mut replay = Replay::default();
        while let Some(pending) = cursor.peek(&mut replay, self)? {
            if pending.meta.tick <= tick {
                cursor.apply(&pending, &mut replay, false, self);
            }
            cursor.advance(pending.length);
        }
        Ok(replay.present.then_some(replay.fields))
    }

    pub fn block_names(&self) -> &HashMap<u64, String> {
        &self.block_names
    }

    pub fn warnings(&self) -> Vec<String> {
        self.warnings.borrow().iter().cloned().collect()
    }

    pub(crate) fn subject(&self, index: usize) -> &SubjectId {
        &self.recordings[index].subject
    }

    pub(crate) fn stream(&self, indices: impl IntoIterator<Item = usize>) -> RecordStream<'_> {
        let mut stream = RecordStream {
            reader: self,
            sources: Vec::new(),
            queue: BinaryHeap::new(),
            failure: None,
        };
        for index in indices {
            let Some(recording) = self.recordings.get(index) else {
                continue;
            };
            stream.sources.push(SubjectStream {
                subject: recording.subject.clone(),
                cursor: RecordingCursor::new(recording),
                replay: Replay::default(),
                pending: None,
            });
            stream.schedule(stream.sources.len() - 1);
        }
        stream
    }

    pub(crate) fn summarize(
        &self,
        index: usize,
        from_tick: u64,
        to_tick: u64,
    ) -> io::Result<SubjectSummary> {
        let mut summary = SubjectSummary::default();
        let Some(recording) = self.recordings.get(index) else {
            return Ok(summary);
        };
        summary.bytes = recording
            .segments
            .iter()
            .map(|segment| segment.length)
            .sum();
        let mut cursor = RecordingCursor::new(recording);
        let mut replay = Replay::default();
        while let Some(pending) = cursor.peek(&mut replay, self)? {
            let tick = pending.meta.tick;
            if (from_tick..=to_tick).contains(&tick) {
                summary.records += 1;
                summary.first_tick = Some(summary.first_tick.map_or(tick, |first| first.min(tick)));
                summary.last_tick = Some(summary.last_tick.map_or(tick, |last| last.max(tick)));
            }
            cursor.advance(pending.length);
        }
        Ok(summary)
    }

    fn warn(&self, label: &str, message: &str) {
        self.warnings
            .borrow_mut()
            .insert(format!("{label}: {message}"));
    }

    fn index_file(&self, path: &Path) -> Vec<SubjectRecording> {
        let mut recordings = Vec::new();
        if let Err(error) = index_segments(path, &mut recordings) {
            self.warn(&path.display().to_string(), &error.to_string());
        }
        recordings
    }

    fn load_block_names(&mut self, path: &Path) -> io::Result<()> {
        let is_session =
            |recording: &SubjectRecording| recording.subject.kind == SubjectKind::Session;
        let session_file = path
            .ancestors()
            .skip(1)
            .take(2)
            .map(|folder| {
                folder.join(format!(
                    "{}.{}",
                    SubjectKind::Session.group(),
                    format::EXTENSION
                ))
            })
            .find(|candidate| candidate.is_file());
        let separate = match session_file {
            Some(session_file) if !self.recordings.iter().any(is_session) => {
                self.index_file(&session_file)
            }
            _ => Vec::new(),
        };
        let Some(session) = self
            .recordings
            .iter()
            .chain(&separate)
            .find(|recording| is_session(recording))
        else {
            return Ok(());
        };
        let mut cursor = RecordingCursor::new(session);
        let mut replay = Replay::default();
        while let Some(pending) = cursor.peek(&mut replay, self)? {
            cursor.apply(&pending, &mut replay, false, self);
            cursor.advance(pending.length);
        }
        self.block_names = replay
            .fields
            .into_iter()
            .filter_map(|(name, value)| {
                let identifier = name.strip_prefix(BLOCK_NAME_PREFIX)?.parse().ok()?;
                match value {
                    JournalValue::Text(block) => Some((identifier, block)),
                    _ => None,
                }
            })
            .collect();
        Ok(())
    }
}

impl RecordStream<'_> {
    fn schedule(&mut self, index: usize) {
        let source = &mut self.sources[index];
        match source.cursor.peek(&mut source.replay, self.reader) {
            Ok(Some(pending)) => {
                self.queue.push(Reverse((pending.meta.sequence, index)));
                source.pending = Some(pending);
            }
            Ok(None) => {
                source.cursor.buffer = Vec::new();
                source.cursor.consumed = 0;
            }
            Err(error) => self.failure = Some(error),
        }
    }
}

impl Iterator for RecordStream<'_> {
    type Item = io::Result<JournalRecord>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(error) = self.failure.take() {
                self.queue.clear();
                return Some(Err(error));
            }
            let Reverse((_, index)) = self.queue.pop()?;
            let source = &mut self.sources[index];
            let Some(pending) = source.pending.take() else {
                continue;
            };
            let kind = source
                .cursor
                .apply(&pending, &mut source.replay, true, self.reader);
            source.cursor.advance(pending.length);
            let record = kind.map(|kind| JournalRecord {
                subject: source.subject.clone(),
                sequence: pending.meta.sequence,
                tick: pending.meta.tick,
                micros: pending.meta.micros,
                source: pending.meta.source,
                kind,
            });
            self.schedule(index);
            if let Some(record) = record {
                return Some(Ok(record));
            }
        }
    }
}

impl RecordingCursor {
    fn new(recording: &SubjectRecording) -> Self {
        Self {
            label: format!("{} ({})", recording.path.display(), recording.subject),
            path: Arc::clone(&recording.path),
            segments: recording.segments.iter().copied().collect(),
            buffer: Vec::new(),
            consumed: 0,
            ended: false,
        }
    }

    fn available(&self) -> &[u8] {
        &self.buffer[self.consumed..]
    }

    fn fill(&mut self, wanted: usize) -> io::Result<bool> {
        if self.available().len() >= wanted {
            return Ok(true);
        }
        self.buffer.drain(..self.consumed);
        self.consumed = 0;
        if self.buffer.capacity() > RETAINED_BUFFER_BYTES && wanted <= RETAINED_BUFFER_BYTES {
            self.buffer.shrink_to(RETAINED_BUFFER_BYTES);
        }
        if self.segments.is_empty() {
            return Ok(false);
        }
        let mut file = File::open(&self.path).map_err(|error| with_path(error, &self.path))?;
        while self.buffer.len() < wanted {
            let Some(segment) = self.segments.front_mut() else {
                return Ok(false);
            };
            let missing = (wanted - self.buffer.len()) as u64;
            let amount = missing.max(READ_CHUNK_BYTES as u64).min(segment.length);
            file.seek(SeekFrom::Start(segment.offset))?;
            if (file.by_ref().take(amount).read_to_end(&mut self.buffer)? as u64) < amount {
                self.segments.clear();
                break;
            }
            segment.offset += amount;
            segment.length -= amount;
            if segment.length == 0 {
                self.segments.pop_front();
            }
        }
        Ok(self.buffer.len() >= wanted)
    }

    fn peek(
        &mut self,
        replay: &mut Replay,
        reader: &JournalReader,
    ) -> io::Result<Option<PendingRecord>> {
        if self.ended {
            return Ok(None);
        }
        loop {
            match self.next_record(replay) {
                Ok(Some(Some(pending))) => return Ok(Some(pending)),
                Ok(Some(None)) => continue,
                Ok(None) => break,
                Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                    reader.warn(
                        &self.label,
                        &format!("leitura interrompida no último registro íntegro ({error})"),
                    );
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        self.ended = true;
        Ok(None)
    }

    fn next_record(&mut self, replay: &mut Replay) -> io::Result<Option<Option<PendingRecord>>> {
        if !self.fill(5)? {
            if self.available().is_empty() {
                return Ok(None);
            }
            return Err(format::invalid_data(TRUNCATED_FILE));
        }
        let Some(length) = format::record_length(self.available()) else {
            return Err(format::invalid_data("tamanho de registro inválido"));
        };
        if !self.fill(length)? {
            return Err(format::invalid_data(TRUNCATED_FILE));
        }
        let (record_type, body) = format::split_record(&self.available()[..length])?;
        if record_type == format::RECORD_DEFINITION {
            let definition = format::read_definition(body)?;
            replay.definitions.insert(definition.identifier, definition);
            self.advance(length);
            return Ok(Some(None));
        }
        let meta = format::read_meta(&mut Decoder::new(body))?;
        Ok(Some(Some(PendingRecord {
            record_type,
            meta,
            length,
        })))
    }

    fn apply(
        &self,
        pending: &PendingRecord,
        replay: &mut Replay,
        capture: bool,
        reader: &JournalReader,
    ) -> Option<RecordKind> {
        let mut decoder = Decoder::new(format::record_body(&self.available()[..pending.length]));
        let decoded = format::read_meta(&mut decoder)
            .and_then(|_| format::read_data_record(pending.record_type, &mut decoder));
        match decoded {
            Ok(record) => Some(replay.apply(record, capture)),
            Err(error) => {
                reader.warn(&self.label, &format!("registro ignorado ({error})"));
                None
            }
        }
    }

    fn advance(&mut self, length: usize) {
        self.consumed += length;
    }
}

impl Replay {
    fn apply(&mut self, record: DataRecord, capture: bool) -> RecordKind {
        match record {
            DataRecord::Update(entries) => {
                self.present = true;
                let mut changes = Vec::new();
                for (identifier, payload) in entries {
                    let Some(definition) = self.definitions.get(&identifier) else {
                        continue;
                    };
                    let delta = match payload {
                        Payload::Scalar(current) => {
                            let previous =
                                self.fields.insert(definition.name.clone(), current.clone());
                            FieldDelta::Value { previous, current }
                        }
                        Payload::Array {
                            total_bytes,
                            ranges,
                        } => FieldDelta::Array(apply_array(
                            &mut self.fields,
                            definition,
                            total_bytes,
                            &ranges,
                            capture,
                        )),
                    };
                    if capture {
                        changes.push(FieldChange {
                            name: definition.name.clone(),
                            delta,
                        });
                    }
                }
                RecordKind::Update(changes)
            }
            DataRecord::Event { name, fields } => {
                self.present = true;
                RecordKind::Event { name, fields }
            }
            DataRecord::ClearFields { prefix } => {
                let mut removed = Vec::new();
                self.fields.retain(|name, _| {
                    let matches = name.starts_with(&prefix);
                    if matches {
                        removed.push(name.clone());
                    }
                    !matches
                });
                RecordKind::ClearFields { prefix, removed }
            }
            DataRecord::Removed => {
                self.present = false;
                let removed = std::mem::take(&mut self.fields).into_keys().collect();
                RecordKind::Removed { removed }
            }
        }
    }
}

fn journal_files(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let mut separated_folders = Vec::new();
    for entry in fs::read_dir(folder).map_err(|error| with_path(error, folder))? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            separated_folders.push(path);
        } else if path
            .extension()
            .is_some_and(|extension| extension == format::EXTENSION)
        {
            paths.push(path);
        }
    }
    for separated in separated_folders {
        if !paths.contains(&separated.with_extension(format::EXTENSION)) {
            paths.extend(journal_files(&separated)?);
        }
    }
    paths.sort();
    Ok(paths)
}

pub(crate) fn index_segments(
    path: &Path,
    recordings: &mut Vec<SubjectRecording>,
) -> io::Result<()> {
    let file = File::open(path)?;
    let path: Arc<Path> = Arc::from(path);
    let total_length = file.metadata()?.len();
    let mut input = BufReader::with_capacity(RETAINED_BUFFER_BYTES, file);
    let mut file_header = [0; format::FILE_HEADER_BYTES];
    read_whole(&mut input, &mut file_header)?;
    format::read_file_header(&mut Decoder::new(&file_header))?;
    let mut positions: HashMap<u32, usize> = HashMap::new();
    let mut offset = format::FILE_HEADER_BYTES as u64;
    while offset < total_length {
        let mut header_bytes = [0; format::SEGMENT_HEADER_BYTES];
        read_whole(&mut input, &mut header_bytes)?;
        let header = format::read_segment_header(&header_bytes)?;
        offset += format::SEGMENT_HEADER_BYTES as u64;
        let end = offset + u64::from(header.length);
        let mut segment = Segment {
            offset,
            length: end.min(total_length) - offset,
        };
        let mut read = 0;
        let position = match positions.get(&header.subject_number) {
            Some(position) => *position,
            None => {
                let mut start =
                    vec![0; segment.length.min(SUBJECT_HEADER_LIMIT_BYTES as u64) as usize];
                read_whole(&mut input, &mut start)?;
                read = start.len() as u64;
                let mut decoder = Decoder::new(&start);
                let subject = format::read_subject(&mut decoder)?;
                let consumed = (start.len() - decoder.remaining()) as u64;
                segment.offset += consumed;
                segment.length -= consumed;
                recordings.push(SubjectRecording {
                    subject,
                    path: Arc::clone(&path),
                    segments: Vec::new(),
                });
                positions.insert(header.subject_number, recordings.len() - 1);
                recordings.len() - 1
            }
        };
        if segment.length > 0 {
            recordings[position].segments.push(segment);
        }
        if end > total_length {
            return Err(format::invalid_data(TRUNCATED_FILE));
        }
        input.seek_relative((u64::from(header.length) - read) as i64)?;
        offset = end;
    }
    Ok(())
}

fn read_whole(input: &mut impl Read, buffer: &mut [u8]) -> io::Result<()> {
    input.read_exact(buffer).map_err(|error| {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            format::invalid_data(TRUNCATED_FILE)
        } else {
            error
        }
    })
}

fn with_path(error: io::Error, path: &Path) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn apply_array(
    fields: &mut BTreeMap<String, JournalValue>,
    definition: &FieldDefinition,
    total_bytes: usize,
    ranges: &[Range],
    capture: bool,
) -> ArrayDelta {
    let signature = definition.signature;
    let created = !matches!(
        fields.get(&definition.name),
        Some(JournalValue::Array(array))
            if array.element == signature.element
                && array.components == signature.components
                && array.layout == signature.layout
                && array.bytes.len() == total_bytes
    );
    if created {
        fields.insert(
            definition.name.clone(),
            JournalValue::Array(JournalArray {
                element: signature.element,
                components: signature.components,
                layout: signature.layout,
                bytes: vec![0; total_bytes],
            }),
        );
    }
    let mut delta = ArrayDelta {
        created,
        element: signature.element,
        components: signature.components,
        layout: signature.layout,
        total_bytes: total_bytes as u64,
        ranges: Vec::new(),
    };
    let Some(JournalValue::Array(array)) = fields.get_mut(&definition.name) else {
        return delta;
    };
    if capture && !created {
        let cell = signature.element.size() * usize::from(signature.components.max(1));
        for range in ranges {
            let start = range.offset / cell * cell;
            let end = (range.offset + range.length)
                .next_multiple_of(cell)
                .min(total_bytes);
            match delta.ranges.last_mut() {
                Some(last) if last.offset as usize + last.previous.len() >= start => {
                    let covered = last.offset as usize + last.previous.len();
                    if end > covered {
                        last.previous.extend_from_slice(&array.bytes[covered..end]);
                    }
                }
                _ => delta.ranges.push(ArrayRange {
                    offset: start as u64,
                    previous: array.bytes[start..end].to_vec(),
                    current: Vec::new(),
                }),
            }
        }
    }
    for range in ranges {
        let target = &mut array.bytes[range.offset..range.offset + range.length];
        if range.pattern_length == format::RANGE_RAW {
            target.copy_from_slice(&range.bytes);
        } else {
            for chunk in target.chunks_mut(range.bytes.len()) {
                chunk.copy_from_slice(&range.bytes[..chunk.len()]);
            }
        }
    }
    if capture && created {
        delta.ranges.push(ArrayRange {
            offset: 0,
            previous: Vec::new(),
            current: array.bytes.clone(),
        });
    } else {
        for range in &mut delta.ranges {
            let start = range.offset as usize;
            range.current = array.bytes[start..start + range.previous.len()].to_vec();
        }
    }
    delta
}
