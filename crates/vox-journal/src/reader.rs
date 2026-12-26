use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::format::{self, DataRecord, Decoder, FieldDefinition, Payload, Range, RecordMeta};
use crate::model::{
    ArrayLayout, ElementKind, JournalArray, JournalSource, JournalValue, SubjectId, SubjectKind,
};

const READ_CHUNK_BYTES: usize = 16 * 1024;
const RETAINED_BUFFER_BYTES: usize = 64 * 1024;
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
    root: PathBuf,
    files: Vec<(SubjectId, PathBuf)>,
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

struct SubjectStream {
    subject: SubjectId,
    cursor: FileCursor,
    replay: Replay,
    pending: Option<PendingRecord>,
}

struct FileCursor {
    path: PathBuf,
    position: u64,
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
        let mut paths = Vec::new();
        let root = if fs::metadata(path)
            .map_err(|error| with_path(error, path))?
            .is_dir()
        {
            collect_files(path, &mut paths)?;
            path.to_path_buf()
        } else {
            paths.push(path.to_path_buf());
            path.parent().map(Path::to_path_buf).unwrap_or_default()
        };
        paths.sort();
        let mut reader = Self {
            root,
            files: Vec::new(),
            block_names: HashMap::new(),
            warnings: RefCell::new(BTreeSet::new()),
        };
        for file_path in paths {
            match read_subject(&file_path) {
                Ok(subject) => reader.files.push((subject, file_path)),
                Err(error) => reader.warn(&file_path, &error.to_string()),
            }
        }
        if reader.files.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("nenhum journal legível em {}", path.display()),
            ));
        }
        reader
            .files
            .sort_by(|(left, _), (right, _)| left.cmp(right));
        reader.load_block_names()?;
        Ok(reader)
    }

    pub fn subjects(&self) -> Vec<SubjectId> {
        self.files
            .iter()
            .map(|(subject, _)| subject.clone())
            .collect()
    }

    pub fn records(&self) -> RecordStream<'_> {
        self.stream(0..self.files.len())
    }

    pub fn read_records(&self) -> io::Result<Vec<JournalRecord>> {
        self.records().collect()
    }

    pub fn state_at(
        &self,
        subject: &SubjectId,
        tick: u64,
    ) -> io::Result<Option<BTreeMap<String, JournalValue>>> {
        let Some((_, path)) = self
            .files
            .iter()
            .find(|(candidate, _)| candidate == subject)
        else {
            return Ok(None);
        };
        let mut cursor = FileCursor::new(path);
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

    pub(crate) fn files(&self) -> &[(SubjectId, PathBuf)] {
        &self.files
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn stream(&self, indices: impl IntoIterator<Item = usize>) -> RecordStream<'_> {
        let mut stream = RecordStream {
            reader: self,
            sources: Vec::new(),
            queue: BinaryHeap::new(),
            failure: None,
        };
        for index in indices {
            let Some((subject, path)) = self.files.get(index) else {
                continue;
            };
            stream.sources.push(SubjectStream {
                subject: subject.clone(),
                cursor: FileCursor::new(path),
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
        let Some((_, path)) = self.files.get(index) else {
            return Ok(summary);
        };
        summary.bytes = fs::metadata(path)?.len();
        let mut cursor = FileCursor::new(path);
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

    fn warn(&self, path: &Path, message: &str) {
        self.warnings
            .borrow_mut()
            .insert(format!("{}: {message}", path.display()));
    }

    fn load_block_names(&mut self) -> io::Result<()> {
        let mut session = self
            .files
            .iter()
            .find(|(subject, _)| subject.kind == SubjectKind::Session)
            .map(|(_, path)| path.clone());
        if session.is_none() {
            session = self
                .root
                .ancestors()
                .take(2)
                .map(|folder| folder.join(format!("session.{}", format::EXTENSION)))
                .find(|path| path.is_file());
        }
        let Some(path) = session else {
            return Ok(());
        };
        let mut cursor = FileCursor::new(&path);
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

impl FileCursor {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            position: 0,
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
        let mut file = File::open(&self.path).map_err(|error| with_path(error, &self.path))?;
        let length = file.metadata()?.len();
        let remaining = length.saturating_sub(self.position);
        let missing = (wanted - self.buffer.len()) as u64;
        let amount = missing.max(READ_CHUNK_BYTES as u64).min(remaining);
        file.seek(SeekFrom::Start(self.position))?;
        file.take(amount).read_to_end(&mut self.buffer)?;
        self.position += amount;
        Ok(self.buffer.len() >= wanted)
    }

    fn skip_header(&mut self) -> io::Result<()> {
        let mut wanted = format::MAGIC.len() + 6;
        loop {
            let complete = self.fill(wanted)?;
            let mut decoder = Decoder::new(self.available());
            match format::read_header(&mut decoder) {
                Ok(subject) => {
                    let mut header = Vec::new();
                    format::put_header(&mut header, &subject);
                    self.consumed += header.len();
                    return Ok(());
                }
                Err(error) if !complete => return Err(error),
                Err(error) if wanted > RETAINED_BUFFER_BYTES => return Err(error),
                Err(_) => wanted += 1,
            }
        }
    }

    fn peek(
        &mut self,
        replay: &mut Replay,
        reader: &JournalReader,
    ) -> io::Result<Option<PendingRecord>> {
        if self.ended {
            return Ok(None);
        }
        if self.position == 0 {
            self.skip_header()?;
        }
        loop {
            match self.next_record(replay) {
                Ok(Some(Some(pending))) => return Ok(Some(pending)),
                Ok(Some(None)) => continue,
                Ok(None) => break,
                Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                    reader.warn(
                        &self.path,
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
            return Err(format::invalid_data("arquivo truncado"));
        }
        let Some(length) = format::record_length(self.available()) else {
            return Err(format::invalid_data("tamanho de registro inválido"));
        };
        if !self.fill(length)? {
            return Err(format::invalid_data("arquivo truncado"));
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
                reader.warn(&self.path, &format!("registro ignorado ({error})"));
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

fn collect_files(folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder).map_err(|error| with_path(error, folder))? {
        let path = entry?.path();
        if path.is_dir() {
            collect_files(&path, files)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == format::EXTENSION)
        {
            files.push(path);
        }
    }
    Ok(())
}

fn read_subject(path: &Path) -> io::Result<SubjectId> {
    let mut header = Vec::new();
    File::open(path)?
        .take(RETAINED_BUFFER_BYTES as u64)
        .read_to_end(&mut header)?;
    format::read_header(&mut Decoder::new(&header))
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
