use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use crate::format::{self, RecordMeta, SegmentHeader, Signature};
use crate::model::{
    ArrayLayout, ElementKind, JournalChange, JournalFields, JournalSource, JournalValue, SubjectId,
};
use crate::separate::separate_subjects;

const BLOCK_BYTES: usize = 64;
const PENDING_LIMIT_BYTES: usize = 32 * 1024 * 1024;
const MINIMUM_FLUSH_INTERVAL: Duration = Duration::from_millis(1);
const UNKNOWN_BLOCK: u64 = u64::MAX;
const HASH_MULTIPLIER: u64 = 0x9E37_79B9_7F4A_7C15;
const HASH_SEEDS: [u64; 4] = [
    0x243F_6A88_85A3_08D3,
    0x1319_8A2E_0370_7344,
    0xA409_3822_299F_31D0,
    0x082E_FA98_EC4E_6C89,
];
const BATCH_LIMIT_BYTES: usize = 8 * 1024 * 1024;
const WRITE_BUFFER_BYTES: usize = 1024 * 1024;
const MESSAGE_OVERHEAD_BYTES: usize = 128;
const FIELD_OVERHEAD_BYTES: usize = 64;

#[derive(Clone, Debug)]
pub struct JournalOptions {
    pub directory: PathBuf,
    pub queue_budget_bytes: usize,
    pub flush_interval: Duration,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JournalSummary {
    pub records: u64,
    pub bytes_written: u64,
    pub subjects: u64,
    pub error: Option<String>,
    pub separation_error: Option<String>,
}

pub struct JournalWriter {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

struct Shared {
    queue: Mutex<Queue>,
    work: Condvar,
    space: Condvar,
    started: Instant,
    budget: usize,
}

#[derive(Default)]
struct Queue {
    messages: VecDeque<Message>,
    queued_bytes: usize,
    next_ticket: u64,
    serving_ticket: u64,
    sequence: u64,
    closing: bool,
    stopped: bool,
    summary: JournalSummary,
}

struct Message {
    subject: SubjectId,
    meta: RecordMeta,
    change: JournalChange,
    size: usize,
}

struct StopGuard {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Encoder {
    directory: PathBuf,
    indices: HashMap<SubjectId, usize>,
    subjects: Vec<SubjectState>,
    containers: Vec<Container>,
    dirty: Vec<usize>,
    pending_bytes: usize,
    body: Vec<u8>,
    runs: Vec<Run>,
    records: u64,
    bytes_written: u64,
}

struct Container {
    group: &'static str,
    path: PathBuf,
    output: BufWriter<File>,
}

struct SubjectState {
    group: &'static str,
    started: bool,
    alive: bool,
    pending: Vec<u8>,
    fields: HashMap<String, FieldState>,
    next_identifier: u64,
}

struct FieldState {
    identifier: u64,
    signature: Signature,
    last: LastValue,
}

enum LastValue {
    Missing,
    Scalar(JournalValue),
    Array {
        total_bytes: usize,
        hashes: Vec<u64>,
    },
}

#[derive(Clone, Copy)]
struct Run {
    offset: usize,
    length: usize,
    pattern_length: u8,
}

struct ArrayUpdate<'a> {
    total_bytes: usize,
    offset: usize,
    bytes: &'a [u8],
}

impl JournalWriter {
    pub fn start(options: JournalOptions) -> io::Result<Self> {
        fs::create_dir_all(&options.directory)?;
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            work: Condvar::new(),
            space: Condvar::new(),
            started: Instant::now(),
            budget: options.queue_budget_bytes,
        });
        let thread_shared = Arc::clone(&shared);
        let flush_interval = options.flush_interval.max(MINIMUM_FLUSH_INTERVAL);
        let encoder = Encoder {
            directory: options.directory,
            ..Encoder::default()
        };
        let thread = thread::Builder::new()
            .name("vox-journal".to_owned())
            .spawn(move || run_writer(thread_shared, encoder, flush_interval))?;
        Ok(Self {
            shared,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub fn submit(
        &self,
        subject: SubjectId,
        source: JournalSource,
        tick: u64,
        change: JournalChange,
    ) {
        let size = message_size(&subject, &change);
        let mut queue = self.shared.queue.lock();
        if queue.closing || queue.stopped {
            return;
        }
        let ticket = queue.next_ticket;
        queue.next_ticket += 1;
        let blocked = |queue: &Queue| {
            !queue.stopped
                && (queue.serving_ticket != ticket
                    || (queue.queued_bytes > 0
                        && queue.queued_bytes.saturating_add(size) > self.shared.budget))
        };
        if blocked(&queue) {
            let _zone = vox_tracy::zone_span("journal_submit_wait");
            while blocked(&queue) {
                self.shared.space.wait(&mut queue);
            }
        }
        if queue.stopped {
            return;
        }
        queue.serving_ticket += 1;
        queue.sequence += 1;
        let meta = RecordMeta {
            sequence: queue.sequence,
            tick,
            micros: self.shared.started.elapsed().as_micros() as u64,
            source,
        };
        queue.queued_bytes = queue.queued_bytes.saturating_add(size);
        queue.messages.push_back(Message {
            subject,
            meta,
            change,
            size,
        });
        self.shared.work.notify_one();
        self.shared.space.notify_all();
    }

    pub fn finish(&self) -> JournalSummary {
        let mut thread = self.thread.lock();
        if let Some(handle) = thread.take() {
            self.shared.queue.lock().closing = true;
            self.shared.work.notify_one();
            if handle.join().is_err() {
                let mut queue = self.shared.queue.lock();
                queue
                    .summary
                    .error
                    .get_or_insert_with(|| "a thread do journal encerrou com falha".to_owned());
            }
        }
        self.shared.queue.lock().summary.clone()
    }
}

impl Drop for JournalWriter {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Drop for StopGuard {
    fn drop(&mut self) {
        let mut queue = self.shared.queue.lock();
        queue.stopped = true;
        queue.messages.clear();
        queue.queued_bytes = 0;
        if thread::panicking() {
            queue
                .summary
                .error
                .get_or_insert_with(|| "a thread do journal encerrou com falha".to_owned());
        }
        self.shared.space.notify_all();
    }
}

impl Encoder {
    fn process(&mut self, message: Message) {
        let Message {
            subject,
            meta,
            change,
            ..
        } = message;
        let index = self.subject_index(&subject);
        let file = &mut self.subjects[index];
        let was_empty = file.pending.is_empty();
        let length_before = file.pending.len();
        if !file.started {
            format::put_subject(&mut file.pending, &subject);
        }
        let written = match change {
            JournalChange::Update(fields) => {
                encode_update(file, meta, &fields, &mut self.body, &mut self.runs)
            }
            JournalChange::Event { name, fields } => {
                encode_event(file, meta, &name, &fields);
                true
            }
            JournalChange::ClearFields { prefix } => encode_clear(file, meta, &prefix),
            JournalChange::Removed => encode_removed(file, meta),
        };
        if !written {
            file.pending.truncate(length_before);
            return;
        }
        file.started = true;
        self.records += 1;
        self.pending_bytes += file.pending.len() - length_before;
        if was_empty {
            self.dirty.push(index);
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.dirty.is_empty() {
            return Ok(());
        }
        let _zone = vox_tracy::zone_span("journal_flush");
        for index in std::mem::take(&mut self.dirty) {
            let subject = &mut self.subjects[index];
            let pending = std::mem::take(&mut subject.pending);
            let group = subject.group;
            let position = self.container_position(group)?;
            let container = &mut self.containers[position];
            let header = format::segment_header(SegmentHeader {
                subject_number: index as u32,
                length: pending.len() as u32,
            });
            container
                .output
                .write_all(&header)
                .and_then(|()| container.output.write_all(&pending))
                .map_err(|error| with_path(error, &container.path))?;
            self.bytes_written += (header.len() + pending.len()) as u64;
        }
        for container in &mut self.containers {
            container
                .output
                .flush()
                .map_err(|error| with_path(error, &container.path))?;
        }
        self.pending_bytes = 0;
        Ok(())
    }

    fn container_position(&mut self, group: &'static str) -> io::Result<usize> {
        if let Some(position) = self
            .containers
            .iter()
            .position(|container| container.group == group)
        {
            return Ok(position);
        }
        let _zone = vox_tracy::zone_span("journal_create_file");
        let path = self
            .directory
            .join(format!("{group}.{}", format::EXTENSION));
        let file = File::create(&path).map_err(|error| with_path(error, &path))?;
        let mut output = BufWriter::with_capacity(WRITE_BUFFER_BYTES, file);
        let header = format::file_header();
        output
            .write_all(&header)
            .map_err(|error| with_path(error, &path))?;
        self.bytes_written += header.len() as u64;
        self.containers.push(Container {
            group,
            path,
            output,
        });
        Ok(self.containers.len() - 1)
    }

    fn subject_index(&mut self, subject: &SubjectId) -> usize {
        if let Some(index) = self.indices.get(subject) {
            return *index;
        }
        let index = self.subjects.len();
        self.subjects.push(SubjectState {
            group: subject.kind.group(),
            started: false,
            alive: false,
            pending: Vec::new(),
            fields: HashMap::new(),
            next_identifier: 0,
        });
        self.indices.insert(subject.clone(), index);
        index
    }

    fn started_subjects(&self) -> u64 {
        self.subjects
            .iter()
            .filter(|subject| subject.started)
            .count() as u64
    }
}

fn run_writer(shared: Arc<Shared>, mut encoder: Encoder, flush_interval: Duration) {
    let _guard = StopGuard {
        shared: Arc::clone(&shared),
    };
    let mut last_flush = Instant::now();
    loop {
        let (batch, finished) = {
            let mut queue = shared.queue.lock();
            if queue.messages.is_empty() && !queue.closing {
                let remaining = flush_interval.saturating_sub(last_flush.elapsed());
                shared.work.wait_for(&mut queue, remaining);
            }
            let batch = take_batch(&mut queue.messages);
            let finished =
                batch.is_empty() && queue.closing && queue.next_ticket == queue.serving_ticket;
            (batch, finished)
        };
        if !batch.is_empty() {
            let _zone = vox_tracy::zone_span("journal_encode");
            let size: usize = batch.iter().map(|message| message.size).sum();
            for message in batch {
                encoder.process(message);
            }
            let mut queue = shared.queue.lock();
            queue.queued_bytes = queue.queued_bytes.saturating_sub(size);
            shared.space.notify_all();
        } else if !finished {
            thread::yield_now();
        }
        let due = finished
            || encoder.pending_bytes >= PENDING_LIMIT_BYTES
            || last_flush.elapsed() >= flush_interval;
        if due {
            let result = encoder.flush();
            last_flush = Instant::now();
            let subjects = encoder.started_subjects();
            let mut queue = shared.queue.lock();
            queue.summary.records = encoder.records;
            queue.summary.bytes_written = encoder.bytes_written;
            queue.summary.subjects = subjects;
            if let Err(error) = result {
                queue.summary.error = Some(error.to_string());
                return;
            }
        }
        if finished {
            encoder.containers.clear();
            let _zone = vox_tracy::zone_span("journal_separate");
            if let Err(error) = separate_subjects(&encoder.directory) {
                shared.queue.lock().summary.separation_error = Some(error.to_string());
            }
            return;
        }
    }
}

fn take_batch(messages: &mut VecDeque<Message>) -> VecDeque<Message> {
    let mut bytes = 0usize;
    let count = messages
        .iter()
        .take_while(|message| {
            let fits = bytes < BATCH_LIMIT_BYTES;
            bytes = bytes.saturating_add(message.size);
            fits
        })
        .count();
    let remaining = messages.split_off(count);
    std::mem::replace(messages, remaining)
}

fn with_path(error: io::Error, path: &Path) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn message_size(subject: &SubjectId, change: &JournalChange) -> usize {
    let fields_size = |fields: &JournalFields| {
        fields
            .iter()
            .map(|(name, value)| {
                let payload = match value {
                    JournalValue::Text(text) => text.len(),
                    JournalValue::Array(array) => array.bytes.len(),
                    JournalValue::Window(window) => window.bytes.len(),
                    _ => 0,
                };
                FIELD_OVERHEAD_BYTES + name.len() + payload
            })
            .sum::<usize>()
    };
    let content = match change {
        JournalChange::Update(fields) => fields_size(fields),
        JournalChange::Event { name, fields } => name.len() + fields_size(fields),
        JournalChange::ClearFields { prefix } => prefix.len(),
        JournalChange::Removed => 0,
    };
    MESSAGE_OVERHEAD_BYTES + subject.name.len() + content
}

fn encode_update(
    file: &mut SubjectState,
    meta: RecordMeta,
    fields: &JournalFields,
    body: &mut Vec<u8>,
    runs: &mut Vec<Run>,
) -> bool {
    body.clear();
    let mut count = 0u64;
    for (name, value) in fields {
        let (signature, array) = describe(value);
        if !file.fields.contains_key(name.as_ref()) {
            file.fields.insert(
                name.as_ref().to_owned(),
                FieldState {
                    identifier: file.next_identifier,
                    signature,
                    last: LastValue::Missing,
                },
            );
            format::put_definition(&mut file.pending, file.next_identifier, name, signature);
            file.next_identifier += 1;
        }
        let Some(state) = file.fields.get_mut(name.as_ref()) else {
            continue;
        };
        if state.signature != signature {
            state.signature = signature;
            state.last = LastValue::Missing;
            format::put_definition(&mut file.pending, state.identifier, name, signature);
        }
        let entry_start = body.len();
        format::put_varint(body, state.identifier);
        body.push(signature.tag);
        let changed = match array {
            Some(update) => encode_array(body, runs, &mut state.last, update),
            None => encode_scalar(body, &mut state.last, value),
        };
        if changed {
            count += 1;
        } else {
            body.truncate(entry_start);
        }
    }
    if count == 0 {
        return false;
    }
    let start = format::begin_record(&mut file.pending, format::RECORD_UPDATE);
    format::put_meta(&mut file.pending, meta);
    format::put_varint(&mut file.pending, count);
    file.pending.extend_from_slice(body);
    format::end_record(&mut file.pending, start);
    file.alive = true;
    true
}

fn describe(value: &JournalValue) -> (Signature, Option<ArrayUpdate<'_>>) {
    match value {
        JournalValue::Array(array) => (
            Signature {
                tag: format::TAG_ARRAY,
                element: array.element,
                components: array.components.max(1),
                layout: array.layout,
            },
            Some(ArrayUpdate {
                total_bytes: array.bytes.len(),
                offset: 0,
                bytes: &array.bytes,
            }),
        ),
        JournalValue::Window(window) => {
            let total_bytes = window.total_bytes as usize;
            let offset = (window.offset as usize).min(total_bytes);
            let length = window.bytes.len().min(total_bytes - offset);
            (
                Signature {
                    tag: format::TAG_ARRAY,
                    element: window.element,
                    components: 1,
                    layout: ArrayLayout::Linear,
                },
                Some(ArrayUpdate {
                    total_bytes,
                    offset,
                    bytes: &window.bytes[..length],
                }),
            )
        }
        scalar => (
            Signature {
                tag: format::scalar_tag(scalar),
                element: ElementKind::U8,
                components: 0,
                layout: ArrayLayout::Linear,
            },
            None,
        ),
    }
}

fn encode_scalar(body: &mut Vec<u8>, last: &mut LastValue, value: &JournalValue) -> bool {
    if let LastValue::Scalar(previous) = last
        && same_scalar(previous, value)
    {
        return false;
    }
    format::put_value(body, value);
    match (last, value) {
        (LastValue::Scalar(JournalValue::Text(previous)), JournalValue::Text(text)) => {
            previous.clone_from(text);
        }
        (last, value) => *last = LastValue::Scalar(value.clone()),
    }
    true
}

fn same_scalar(previous: &JournalValue, current: &JournalValue) -> bool {
    match (previous, current) {
        (JournalValue::Float(previous), JournalValue::Float(current)) => {
            previous.to_bits() == current.to_bits()
        }
        (JournalValue::Double(previous), JournalValue::Double(current)) => {
            previous.to_bits() == current.to_bits()
        }
        (JournalValue::FloatVector(previous), JournalValue::FloatVector(current)) => {
            previous.map(f32::to_bits) == current.map(f32::to_bits)
        }
        (previous, current) => previous == current,
    }
}

fn encode_array(
    body: &mut Vec<u8>,
    runs: &mut Vec<Run>,
    last: &mut LastValue,
    update: ArrayUpdate,
) -> bool {
    let total_bytes = update.total_bytes;
    let created =
        !matches!(last, LastValue::Array { total_bytes: previous, .. } if *previous == total_bytes);
    if created {
        let mut hashes = vec![hash_block(&[0; BLOCK_BYTES]); total_bytes.div_ceil(BLOCK_BYTES)];
        let tail = total_bytes % BLOCK_BYTES;
        if tail != 0
            && let Some(hash) = hashes.last_mut()
        {
            *hash = hash_block(&[0; BLOCK_BYTES][..tail]);
        }
        *last = LastValue::Array {
            total_bytes,
            hashes,
        };
    }
    let LastValue::Array { hashes, .. } = last else {
        return false;
    };
    runs.clear();
    let end = update.offset + update.bytes.len();
    let mut position = update.offset;
    while position < end {
        let block = position / BLOCK_BYTES;
        let block_start = block * BLOCK_BYTES;
        let block_end = (block_start + BLOCK_BYTES).min(total_bytes);
        let covered_end = end.min(block_end);
        let covered = &update.bytes[position - update.offset..covered_end - update.offset];
        let whole = position == block_start && covered_end == block_end;
        let hash = if whole {
            hash_block(covered)
        } else {
            UNKNOWN_BLOCK
        };
        if !whole || hashes[block] != hash {
            hashes[block] = hash;
            push_run(runs, &update, position, covered);
        }
        position = covered_end;
    }
    if runs.is_empty() && !created {
        return false;
    }
    format::put_varint(body, total_bytes as u64);
    format::put_varint(body, runs.len() as u64);
    for run in runs.iter() {
        format::put_varint(body, run.offset as u64);
        format::put_varint(body, run.length as u64);
        body.push(run.pattern_length);
        let stored = if run.pattern_length == format::RANGE_RAW {
            run.length
        } else {
            usize::from(run.pattern_length)
        };
        let start = run.offset - update.offset;
        body.extend_from_slice(&update.bytes[start..start + stored]);
    }
    true
}

fn push_run(runs: &mut Vec<Run>, source: &ArrayUpdate, offset: usize, bytes: &[u8]) {
    let pattern_length = [1usize, 2, 4, 8]
        .into_iter()
        .find(|&period| bytes.len() > period && bytes[period..] == bytes[..bytes.len() - period])
        .map_or(format::RANGE_RAW, |period| period as u8);
    if let Some(previous) = runs.last_mut()
        && previous.offset + previous.length == offset
        && previous.pattern_length == pattern_length
        && continues_run(source, previous, bytes)
    {
        previous.length += bytes.len();
        return;
    }
    runs.push(Run {
        offset,
        length: bytes.len(),
        pattern_length,
    });
}

fn continues_run(source: &ArrayUpdate, previous: &Run, bytes: &[u8]) -> bool {
    if previous.pattern_length == format::RANGE_RAW {
        return true;
    }
    let period = usize::from(previous.pattern_length);
    let start = previous.offset - source.offset;
    previous.length.is_multiple_of(period) && source.bytes[start..start + period] == bytes[..period]
}

fn hash_block(bytes: &[u8]) -> u64 {
    let mut lanes = HASH_SEEDS;
    let (groups, rest) = bytes.as_chunks::<32>();
    for group in groups {
        let (words, _) = group.as_chunks::<8>();
        for (lane, word) in lanes.iter_mut().zip(words) {
            *lane = mix(*lane, u64::from_le_bytes(*word));
        }
    }
    for (lane, chunk) in lanes.iter_mut().zip(rest.chunks(8)) {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        *lane = mix(*lane, u64::from_le_bytes(word));
    }
    lanes.into_iter().fold(bytes.len() as u64, mix)
}

fn mix(hash: u64, word: u64) -> u64 {
    let product = (hash ^ word).wrapping_mul(HASH_MULTIPLIER);
    product ^ (product >> 29)
}

fn encode_event(file: &mut SubjectState, meta: RecordMeta, name: &str, fields: &JournalFields) {
    let start = format::begin_record(&mut file.pending, format::RECORD_EVENT);
    format::put_meta(&mut file.pending, meta);
    format::put_string(&mut file.pending, name);
    format::put_varint(&mut file.pending, fields.len() as u64);
    for (field, value) in fields {
        format::put_string(&mut file.pending, field);
        file.pending.push(format::scalar_tag(value));
        format::put_value(&mut file.pending, value);
    }
    format::end_record(&mut file.pending, start);
    file.alive = true;
}

fn encode_clear(file: &mut SubjectState, meta: RecordMeta, prefix: &str) -> bool {
    let count_before = file.fields.len();
    file.fields.retain(|name, _| !name.starts_with(prefix));
    if file.fields.len() == count_before {
        return false;
    }
    let start = format::begin_record(&mut file.pending, format::RECORD_CLEAR);
    format::put_meta(&mut file.pending, meta);
    format::put_string(&mut file.pending, prefix);
    format::end_record(&mut file.pending, start);
    true
}

fn encode_removed(file: &mut SubjectState, meta: RecordMeta) -> bool {
    if !file.alive {
        return false;
    }
    file.alive = false;
    file.fields = HashMap::new();
    let start = format::begin_record(&mut file.pending, format::RECORD_REMOVED);
    format::put_meta(&mut file.pending, meta);
    format::end_record(&mut file.pending, start);
    true
}
