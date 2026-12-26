use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::Path;

use crate::model::{ArrayLayout, ElementKind, JournalValue, SubjectId, SubjectKind};
use crate::reader::{ArrayDelta, FieldDelta, JournalReader, JournalRecord, RecordKind};

const DEFAULT_MAXIMUM_CELLS: usize = 64;
const CHUNK_EDGE: i64 = 32;

#[derive(Clone, Debug)]
pub struct ReportFilters {
    pub subjects: Vec<String>,
    pub field: Option<String>,
    pub from_tick: Option<u64>,
    pub to_tick: Option<u64>,
    pub max_cells: usize,
}

struct Renderer<'a> {
    block_names: &'a HashMap<u64, String>,
    filters: &'a ReportFilters,
}

impl Default for ReportFilters {
    fn default() -> Self {
        Self {
            subjects: Vec::new(),
            field: None,
            from_tick: None,
            to_tick: None,
            max_cells: DEFAULT_MAXIMUM_CELLS,
        }
    }
}

pub fn write_list(
    reader: &JournalReader,
    filters: &ReportFilters,
    output: &mut dyn Write,
) -> io::Result<()> {
    writeln!(
        output,
        "{:<40} {:>10} {:>12} {:>12} {:>14}",
        "sujeito", "registros", "primeiro", "último", "bytes"
    )?;
    let from_tick = filters.from_tick.unwrap_or(0);
    let to_tick = filters.to_tick.unwrap_or(u64::MAX);
    let tick_text =
        |tick: Option<u64>| tick.map_or_else(|| "-".to_owned(), |tick| tick.to_string());
    for index in selected(reader, filters) {
        let summary = reader.summarize(index, from_tick, to_tick)?;
        writeln!(
            output,
            "{:<40} {:>10} {:>12} {:>12} {:>14}",
            reader.files()[index].0.to_string(),
            summary.records,
            tick_text(summary.first_tick),
            tick_text(summary.last_tick),
            summary.bytes
        )?;
    }
    Ok(())
}

pub fn write_timeline(
    reader: &JournalReader,
    filters: &ReportFilters,
    output: &mut dyn Write,
) -> io::Result<()> {
    write_records(reader, filters, selected(reader, filters), output)
}

pub fn write_text(
    reader: &JournalReader,
    filters: &ReportFilters,
    directory: Option<&Path>,
    output: &mut dyn Write,
) -> io::Result<()> {
    for index in selected(reader, filters) {
        let (subject, path) = &reader.files()[index];
        match directory {
            Some(directory) => {
                let relative = path.strip_prefix(reader.root()).unwrap_or(path);
                let target = directory.join(relative).with_extension("txt");
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut file = BufWriter::new(File::create(&target)?);
                write_records(reader, filters, [index], &mut file)?;
                file.flush()?;
                writeln!(output, "{subject} → {}", target.display())?;
            }
            None => {
                writeln!(output, "== {subject}")?;
                write_records(reader, filters, [index], output)?;
            }
        }
    }
    Ok(())
}

pub fn write_state(
    reader: &JournalReader,
    tick: u64,
    filters: &ReportFilters,
    output: &mut dyn Write,
) -> io::Result<()> {
    let renderer = Renderer {
        block_names: reader.block_names(),
        filters,
    };
    for index in selected(reader, filters) {
        let subject = &reader.files()[index].0;
        let Some(fields) = reader.state_at(subject, tick)? else {
            continue;
        };
        renderer.write_fields(subject, tick, &fields, output)?;
    }
    Ok(())
}

fn selected(reader: &JournalReader, filters: &ReportFilters) -> Vec<usize> {
    reader
        .files()
        .iter()
        .enumerate()
        .filter(|(_, (subject, _))| {
            let label = subject.to_string();
            filters.subjects.is_empty()
                || filters
                    .subjects
                    .iter()
                    .any(|wanted| label.contains(wanted.as_str()))
        })
        .map(|(index, _)| index)
        .collect()
}

fn write_records(
    reader: &JournalReader,
    filters: &ReportFilters,
    indices: impl IntoIterator<Item = usize>,
    output: &mut dyn Write,
) -> io::Result<()> {
    let renderer = Renderer {
        block_names: reader.block_names(),
        filters,
    };
    let ticks = filters.from_tick.unwrap_or(0)..=filters.to_tick.unwrap_or(u64::MAX);
    for record in reader.stream(indices) {
        let record = record?;
        if ticks.contains(&record.tick) {
            renderer.write_record(&record, output)?;
        }
    }
    Ok(())
}

fn scalar_text(value: &JournalValue) -> Option<String> {
    Some(match value {
        JournalValue::Bool(flag) => flag.to_string(),
        JournalValue::Unsigned(number) => number.to_string(),
        JournalValue::Signed(number) => number.to_string(),
        JournalValue::Float(number) => format!("{number:?}"),
        JournalValue::Double(number) => format!("{number:?}"),
        JournalValue::Text(text) => text.replace('\r', "\\r").replace('\n', "\\n"),
        JournalValue::IntegerVector([x, y, z]) => format!("({x},{y},{z})"),
        JournalValue::FloatVector([x, y, z]) => format!("({x:?},{y:?},{z:?})"),
        JournalValue::Array(_) | JournalValue::Window(_) => return None,
    })
}

fn chunk_coordinates(subject: &SubjectId) -> Option<[i64; 3]> {
    if subject.kind != SubjectKind::Chunk {
        return None;
    }
    let mut parts = subject.name.split('_').map(str::parse);
    let coordinates = [
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    ];
    parts.next().is_none().then_some(coordinates)
}

fn cell_position(subject: &SubjectId, layout: ArrayLayout, index: usize) -> String {
    match layout {
        ArrayLayout::Linear => format!("[{index}]"),
        ArrayLayout::ChunkVoxels => {
            let index = index as i64;
            let mut position = [index >> 10, index & 31, (index >> 5) & 31];
            if let Some(chunk) = chunk_coordinates(subject) {
                for (axis, coordinate) in position.iter_mut().enumerate() {
                    *coordinate += chunk[axis] * CHUNK_EDGE;
                }
            }
            let [x, y, z] = position;
            format!("({x},{y},{z})")
        }
    }
}

impl Renderer<'_> {
    fn matches(&self, name: &str) -> bool {
        self.filters
            .field
            .as_ref()
            .is_none_or(|wanted| name.contains(wanted.as_str()))
    }

    fn element_text(&self, element: ElementKind, bytes: &[u8]) -> String {
        let mut word = [0; 8];
        word[..bytes.len()].copy_from_slice(bytes);
        let number = u64::from_le_bytes(word);
        match element {
            ElementKind::U8 | ElementKind::U16 | ElementKind::U32 | ElementKind::U64 => {
                number.to_string()
            }
            ElementKind::I8 => (number as u8 as i8).to_string(),
            ElementKind::I32 => (number as u32 as i32).to_string(),
            ElementKind::F32 => format!("{:?}", f32::from_bits(number as u32)),
            ElementKind::Hex32 => format!("0x{number:08x}"),
            ElementKind::BlockId => self
                .block_names
                .get(&number)
                .cloned()
                .unwrap_or_else(|| format!("bloco#{number}")),
        }
    }

    fn cell_text(&self, element: ElementKind, cell: &[u8]) -> String {
        let size = element.size();
        if cell.len() <= size {
            return if cell.len() == size {
                self.element_text(element, cell)
            } else {
                format!("{cell:02x?}")
            };
        }
        let components: Vec<String> = cell
            .chunks_exact(size)
            .map(|component| self.element_text(element, component))
            .collect();
        format!("({})", components.join(","))
    }

    fn summary(&self, element: ElementKind, components: u8, bytes: &[u8]) -> String {
        let cell = element.size() * usize::from(components.max(1));
        let mut counts: HashMap<&[u8], u64> = HashMap::new();
        for value in bytes.chunks(cell) {
            *counts.entry(value).or_default() += 1;
        }
        let mut ordered: Vec<(&[u8], u64)> = counts.into_iter().collect();
        ordered.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(right.0)));
        let shown = match self.filters.max_cells {
            0 => ordered.len(),
            limit => limit.min(ordered.len()),
        };
        let mut text = format!("[{} células] ", bytes.len().div_ceil(cell));
        for (position, (value, count)) in ordered[..shown].iter().enumerate() {
            let separator = if position == 0 { "" } else { ", " };
            let _ = write!(
                text,
                "{separator}{}×{count}",
                self.cell_text(element, value)
            );
        }
        if shown < ordered.len() {
            let _ = write!(text, ", … mais {} valores", ordered.len() - shown);
        }
        text
    }

    fn value_text(&self, value: &JournalValue) -> String {
        match value {
            JournalValue::Array(array) => {
                self.summary(array.element, array.components, &array.bytes)
            }
            JournalValue::Window(window) => {
                let summary = self.summary(window.element, 1, &window.bytes);
                format!("janela em {}: {summary}", window.offset)
            }
            scalar => scalar_text(scalar).unwrap_or_default(),
        }
    }

    fn write_record(&self, record: &JournalRecord, output: &mut dyn Write) -> io::Result<()> {
        let prefix = format!(
            "tick {} +{}.{:06}s #{} {} [{}]",
            record.tick,
            record.micros / 1_000_000,
            record.micros % 1_000_000,
            record.sequence,
            record.subject,
            record.source.label()
        );
        match &record.kind {
            RecordKind::Update(changes) => {
                for change in changes.iter().filter(|change| self.matches(&change.name)) {
                    let name = &change.name;
                    match &change.delta {
                        FieldDelta::Value { previous, current } => match previous {
                            Some(previous) => writeln!(
                                output,
                                "{prefix} {name}: {} → {}",
                                self.value_text(previous),
                                self.value_text(current)
                            )?,
                            None => {
                                writeln!(output, "{prefix} {name}: {}", self.value_text(current))?
                            }
                        },
                        FieldDelta::Array(delta) => {
                            self.write_array(&prefix, &record.subject, name, delta, output)?;
                        }
                    }
                }
            }
            RecordKind::Event { name, fields } => {
                let whole = self.matches(name);
                let shown: Vec<String> = fields
                    .iter()
                    .filter(|(field, _)| whole || self.matches(field))
                    .map(|(field, value)| format!("{field}={}", self.value_text(value)))
                    .collect();
                if whole || !shown.is_empty() {
                    let separator = if shown.is_empty() { "" } else { ": " };
                    writeln!(
                        output,
                        "{prefix} evento {name}{separator}{}",
                        shown.join(", ")
                    )?;
                }
            }
            RecordKind::ClearFields { removed, .. } => {
                let shown: Vec<&str> = removed
                    .iter()
                    .map(String::as_str)
                    .filter(|name| self.matches(name))
                    .collect();
                if !shown.is_empty() {
                    writeln!(output, "{prefix} campos removidos: {}", shown.join(", "))?;
                }
            }
            RecordKind::Removed { removed } => {
                if self.filters.field.is_none() || removed.iter().any(|name| self.matches(name)) {
                    writeln!(output, "{prefix} removido")?;
                }
            }
        }
        Ok(())
    }

    fn write_array(
        &self,
        prefix: &str,
        subject: &SubjectId,
        name: &str,
        delta: &ArrayDelta,
        output: &mut dyn Write,
    ) -> io::Result<()> {
        let size = delta.element.size() * usize::from(delta.components.max(1));
        let limit = self.filters.max_cells;
        if delta.created {
            for range in &delta.ranges {
                if limit == 0 {
                    for (index, cell) in range.current.chunks(size).enumerate() {
                        writeln!(
                            output,
                            "{prefix} {name} {}: {}",
                            cell_position(subject, delta.layout, index),
                            self.cell_text(delta.element, cell)
                        )?;
                    }
                } else {
                    writeln!(
                        output,
                        "{prefix} {name}: array novo {}",
                        self.summary(delta.element, delta.components, &range.current)
                    )?;
                }
            }
            return Ok(());
        }
        let mut changed = 0;
        for range in &delta.ranges {
            let first = range.offset as usize / size;
            let cells = range.previous.chunks(size).zip(range.current.chunks(size));
            for (position, (previous, current)) in cells.enumerate() {
                if previous == current {
                    continue;
                }
                changed += 1;
                if limit == 0 || changed <= limit {
                    writeln!(
                        output,
                        "{prefix} {name} {}: {} → {}",
                        cell_position(subject, delta.layout, first + position),
                        self.cell_text(delta.element, previous),
                        self.cell_text(delta.element, current)
                    )?;
                }
            }
        }
        if limit != 0 && changed > limit {
            writeln!(
                output,
                "{prefix} {name}: … mais {} células",
                changed - limit
            )?;
        }
        Ok(())
    }

    fn write_fields(
        &self,
        subject: &SubjectId,
        tick: u64,
        fields: &BTreeMap<String, JournalValue>,
        output: &mut dyn Write,
    ) -> io::Result<()> {
        let mut shown = fields
            .iter()
            .filter(|(name, _)| self.matches(name))
            .peekable();
        if shown.peek().is_none() && self.filters.field.is_some() {
            return Ok(());
        }
        writeln!(output, "== {subject} (tick {tick})")?;
        for (name, value) in shown {
            match value {
                JournalValue::Array(array) if self.filters.max_cells == 0 => {
                    let size = array.element.size() * usize::from(array.components.max(1));
                    for (index, cell) in array.bytes.chunks(size).enumerate() {
                        writeln!(
                            output,
                            "  {name} {}: {}",
                            cell_position(subject, array.layout, index),
                            self.cell_text(array.element, cell)
                        )?;
                    }
                }
                value => writeln!(output, "  {name}: {}", self.value_text(value))?,
            }
        }
        Ok(())
    }
}
