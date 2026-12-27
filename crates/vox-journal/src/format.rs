use std::io;

use crate::model::{
    ArrayLayout, ArrayWindow, ElementKind, JournalArray, JournalSource, JournalValue, SubjectId,
    SubjectKind,
};

pub(crate) const MAGIC: &[u8; 8] = b"VOXJRNL\0";
pub(crate) const VERSION: u32 = 2;
pub(crate) const EXTENSION: &str = "vjl";
pub(crate) const FILE_HEADER_BYTES: usize = MAGIC.len() + 4;
pub(crate) const SEGMENT_HEADER_BYTES: usize = 12;

pub(crate) const RECORD_DEFINITION: u8 = 1;
pub(crate) const RECORD_UPDATE: u8 = 2;
pub(crate) const RECORD_EVENT: u8 = 3;
pub(crate) const RECORD_CLEAR: u8 = 4;
pub(crate) const RECORD_REMOVED: u8 = 5;

pub(crate) const TAG_ARRAY: u8 = 9;
pub(crate) const RANGE_RAW: u8 = 0;

const TAG_BOOL: u8 = 1;
const TAG_UNSIGNED: u8 = 2;
const TAG_SIGNED: u8 = 3;
const TAG_FLOAT: u8 = 4;
const TAG_DOUBLE: u8 = 5;
const TAG_TEXT: u8 = 6;
const TAG_INTEGER_VECTOR: u8 = 7;
const TAG_FLOAT_VECTOR: u8 = 8;
const TAG_WINDOW: u8 = 10;

const RECORD_PREFIX_BYTES: usize = 5;
const CHECKSUM_BYTES: usize = 4;
const MAXIMUM_ARRAY_BYTES: u64 = 1 << 32;

const SUBJECT_KINDS: [SubjectKind; 8] = [
    SubjectKind::Session,
    SubjectKind::Game,
    SubjectKind::Player,
    SubjectKind::Mob,
    SubjectKind::Entity,
    SubjectKind::Structure,
    SubjectKind::Chunk,
    SubjectKind::Vram,
];
const SOURCES: [JournalSource; 4] = [
    JournalSource::Main,
    JournalSource::VoxelWorker,
    JournalSource::FluidWorker,
    JournalSource::Gpu,
];
const ELEMENTS: [ElementKind; 9] = [
    ElementKind::U8,
    ElementKind::U16,
    ElementKind::U32,
    ElementKind::U64,
    ElementKind::I8,
    ElementKind::I32,
    ElementKind::F32,
    ElementKind::BlockId,
    ElementKind::Hex32,
];
const LAYOUTS: [ArrayLayout; 2] = [ArrayLayout::Linear, ArrayLayout::ChunkVoxels];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Signature {
    pub(crate) tag: u8,
    pub(crate) element: ElementKind,
    pub(crate) components: u8,
    pub(crate) layout: ArrayLayout,
}

#[derive(Clone, Debug)]
pub(crate) struct FieldDefinition {
    pub(crate) identifier: u64,
    pub(crate) name: String,
    pub(crate) signature: Signature,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SegmentHeader {
    pub(crate) subject_number: u32,
    pub(crate) length: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecordMeta {
    pub(crate) sequence: u64,
    pub(crate) tick: u64,
    pub(crate) micros: u64,
    pub(crate) source: JournalSource,
}

#[derive(Debug)]
pub(crate) struct Range {
    pub(crate) offset: usize,
    pub(crate) length: usize,
    pub(crate) pattern_length: u8,
    pub(crate) bytes: Vec<u8>,
}

#[derive(Debug)]
pub(crate) enum Payload {
    Scalar(JournalValue),
    Array {
        total_bytes: usize,
        ranges: Vec<Range>,
    },
}

#[derive(Debug)]
pub(crate) enum DataRecord {
    Update(Vec<(u64, Payload)>),
    Event {
        name: String,
        fields: Vec<(String, JournalValue)>,
    },
    ClearFields {
        prefix: String,
    },
    Removed,
}

pub(crate) struct Decoder<'a> {
    bytes: &'a [u8],
}

impl<'a> Decoder<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn take(&mut self, length: usize) -> io::Result<&'a [u8]> {
        if length > self.bytes.len() {
            return Err(invalid_data("registro menor que o declarado"));
        }
        let (taken, rest) = self.bytes.split_at(length);
        self.bytes = rest;
        Ok(taken)
    }

    pub(crate) fn byte(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub(crate) fn varint(&mut self) -> io::Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(invalid_data("inteiro de tamanho variável longo demais"))
    }

    pub(crate) fn length(&mut self) -> io::Result<usize> {
        usize::try_from(self.varint()?).map_err(|_| invalid_data("tamanho fora do intervalo"))
    }

    pub(crate) fn string(&mut self) -> io::Result<String> {
        let length = self.length()?;
        String::from_utf8(self.take(length)?.to_vec()).map_err(|_| invalid_data("texto inválido"))
    }

    fn signed(&mut self) -> io::Result<i64> {
        let value = self.varint()?;
        Ok((value >> 1) as i64 ^ -((value & 1) as i64))
    }

    fn float(&mut self) -> io::Result<f32> {
        let mut word = [0; 4];
        word.copy_from_slice(self.take(4)?);
        Ok(f32::from_le_bytes(word))
    }

    fn double(&mut self) -> io::Result<f64> {
        let mut word = [0; 8];
        word.copy_from_slice(self.take(8)?);
        Ok(f64::from_le_bytes(word))
    }
}

pub(crate) fn invalid_data(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(crate) fn put_varint(buffer: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        buffer.push(value as u8 | 0x80);
        value >>= 7;
    }
    buffer.push(value as u8);
}

pub(crate) fn put_string(buffer: &mut Vec<u8>, text: &str) {
    put_varint(buffer, text.len() as u64);
    buffer.extend_from_slice(text.as_bytes());
}

pub(crate) fn file_header() -> [u8; FILE_HEADER_BYTES] {
    let mut header = [0; FILE_HEADER_BYTES];
    header[..MAGIC.len()].copy_from_slice(MAGIC);
    header[MAGIC.len()..].copy_from_slice(&VERSION.to_le_bytes());
    header
}

pub(crate) fn read_file_header(decoder: &mut Decoder) -> io::Result<()> {
    if decoder.take(MAGIC.len())? != MAGIC {
        return Err(invalid_data("não é um arquivo de journal"));
    }
    if decoder.take(4)? != VERSION.to_le_bytes() {
        return Err(invalid_data("versão de journal não suportada"));
    }
    Ok(())
}

pub(crate) fn segment_header(header: SegmentHeader) -> [u8; SEGMENT_HEADER_BYTES] {
    let mut bytes = [0; SEGMENT_HEADER_BYTES];
    bytes[..4].copy_from_slice(&header.subject_number.to_le_bytes());
    bytes[4..8].copy_from_slice(&header.length.to_le_bytes());
    let checksum = crc32fast::hash(&bytes[..8]);
    bytes[8..].copy_from_slice(&checksum.to_le_bytes());
    bytes
}

pub(crate) fn read_segment_header(bytes: &[u8; SEGMENT_HEADER_BYTES]) -> io::Result<SegmentHeader> {
    let ([number, length, checksum], _) = bytes.as_chunks::<4>() else {
        return Err(invalid_data("segmento incompleto"));
    };
    if crc32fast::hash(&bytes[..8]).to_le_bytes() != *checksum {
        return Err(invalid_data("segmento inválido"));
    }
    Ok(SegmentHeader {
        subject_number: u32::from_le_bytes(*number),
        length: u32::from_le_bytes(*length),
    })
}

pub(crate) fn put_subject(buffer: &mut Vec<u8>, subject: &SubjectId) {
    buffer.push(subject.kind as u8);
    put_string(buffer, &subject.name);
}

pub(crate) fn read_subject(decoder: &mut Decoder) -> io::Result<SubjectId> {
    let kind = lookup(&SUBJECT_KINDS, decoder.byte()?)?;
    Ok(SubjectId {
        kind,
        name: decoder.string()?,
    })
}

pub(crate) fn begin_record(buffer: &mut Vec<u8>, record_type: u8) -> usize {
    let start = buffer.len();
    buffer.push(record_type);
    buffer.extend_from_slice(&[0; 4]);
    start
}

pub(crate) fn end_record(buffer: &mut Vec<u8>, start: usize) {
    let body_length = (buffer.len() - start - RECORD_PREFIX_BYTES) as u32;
    buffer[start + 1..start + RECORD_PREFIX_BYTES].copy_from_slice(&body_length.to_le_bytes());
    let checksum = crc32fast::hash(&buffer[start..]);
    buffer.extend_from_slice(&checksum.to_le_bytes());
}

pub(crate) fn record_length(bytes: &[u8]) -> Option<usize> {
    let prefix = bytes.get(1..RECORD_PREFIX_BYTES)?;
    let body_length = u32::from_le_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]) as usize;
    body_length.checked_add(RECORD_PREFIX_BYTES + CHECKSUM_BYTES)
}

pub(crate) fn split_record(record: &[u8]) -> io::Result<(u8, &[u8])> {
    let Some(checked_length) = record.len().checked_sub(CHECKSUM_BYTES) else {
        return Err(invalid_data("registro incompleto"));
    };
    let (checked, checksum) = record.split_at(checked_length);
    if checked_length < RECORD_PREFIX_BYTES || crc32fast::hash(checked).to_le_bytes() != checksum {
        return Err(invalid_data("CRC inválido"));
    }
    Ok((checked[0], &checked[RECORD_PREFIX_BYTES..]))
}

pub(crate) fn record_body(record: &[u8]) -> &[u8] {
    &record[RECORD_PREFIX_BYTES..record.len() - CHECKSUM_BYTES]
}

pub(crate) fn put_definition(
    buffer: &mut Vec<u8>,
    identifier: u64,
    name: &str,
    signature: Signature,
) {
    let start = begin_record(buffer, RECORD_DEFINITION);
    put_varint(buffer, identifier);
    put_string(buffer, name);
    buffer.push(signature.tag);
    buffer.push(signature.element as u8);
    buffer.push(signature.components);
    buffer.push(signature.layout as u8);
    end_record(buffer, start);
}

pub(crate) fn read_definition(body: &[u8]) -> io::Result<FieldDefinition> {
    let mut decoder = Decoder::new(body);
    Ok(FieldDefinition {
        identifier: decoder.varint()?,
        name: decoder.string()?,
        signature: Signature {
            tag: decoder.byte()?,
            element: lookup(&ELEMENTS, decoder.byte()?)?,
            components: decoder.byte()?,
            layout: lookup(&LAYOUTS, decoder.byte()?)?,
        },
    })
}

pub(crate) fn put_meta(buffer: &mut Vec<u8>, meta: RecordMeta) {
    put_varint(buffer, meta.sequence);
    put_varint(buffer, meta.tick);
    put_varint(buffer, meta.micros);
    buffer.push(meta.source as u8);
}

pub(crate) fn read_meta(decoder: &mut Decoder) -> io::Result<RecordMeta> {
    Ok(RecordMeta {
        sequence: decoder.varint()?,
        tick: decoder.varint()?,
        micros: decoder.varint()?,
        source: lookup(&SOURCES, decoder.byte()?)?,
    })
}

pub(crate) fn scalar_tag(value: &JournalValue) -> u8 {
    match value {
        JournalValue::Bool(_) => TAG_BOOL,
        JournalValue::Unsigned(_) => TAG_UNSIGNED,
        JournalValue::Signed(_) => TAG_SIGNED,
        JournalValue::Float(_) => TAG_FLOAT,
        JournalValue::Double(_) => TAG_DOUBLE,
        JournalValue::Text(_) => TAG_TEXT,
        JournalValue::IntegerVector(_) => TAG_INTEGER_VECTOR,
        JournalValue::FloatVector(_) => TAG_FLOAT_VECTOR,
        JournalValue::Array(_) => TAG_ARRAY,
        JournalValue::Window(_) => TAG_WINDOW,
    }
}

pub(crate) fn put_value(buffer: &mut Vec<u8>, value: &JournalValue) {
    match value {
        JournalValue::Bool(flag) => buffer.push(u8::from(*flag)),
        JournalValue::Unsigned(number) => put_varint(buffer, *number),
        JournalValue::Signed(number) => put_signed(buffer, *number),
        JournalValue::Float(number) => buffer.extend_from_slice(&number.to_le_bytes()),
        JournalValue::Double(number) => buffer.extend_from_slice(&number.to_le_bytes()),
        JournalValue::Text(text) => put_string(buffer, text),
        JournalValue::IntegerVector(vector) => {
            for component in vector {
                put_signed(buffer, i64::from(*component));
            }
        }
        JournalValue::FloatVector(vector) => {
            for component in vector {
                buffer.extend_from_slice(&component.to_le_bytes());
            }
        }
        JournalValue::Array(array) => {
            buffer.push(array.element as u8);
            buffer.push(array.components);
            buffer.push(array.layout as u8);
            put_varint(buffer, array.bytes.len() as u64);
            buffer.extend_from_slice(&array.bytes);
        }
        JournalValue::Window(window) => {
            buffer.push(window.element as u8);
            put_varint(buffer, window.total_bytes);
            put_varint(buffer, window.offset);
            put_varint(buffer, window.bytes.len() as u64);
            buffer.extend_from_slice(&window.bytes);
        }
    }
}

pub(crate) fn read_data_record(record_type: u8, decoder: &mut Decoder) -> io::Result<DataRecord> {
    Ok(match record_type {
        RECORD_UPDATE => {
            let count = decoder.length()?;
            let mut entries = Vec::new();
            for _ in 0..count {
                let identifier = decoder.varint()?;
                let tag = decoder.byte()?;
                let payload = if tag == TAG_ARRAY {
                    read_array_payload(decoder)?
                } else {
                    Payload::Scalar(read_value(tag, decoder)?)
                };
                entries.push((identifier, payload));
            }
            DataRecord::Update(entries)
        }
        RECORD_EVENT => {
            let name = decoder.string()?;
            let count = decoder.length()?;
            let mut fields = Vec::new();
            for _ in 0..count {
                let field = decoder.string()?;
                let tag = decoder.byte()?;
                fields.push((field, read_value(tag, decoder)?));
            }
            DataRecord::Event { name, fields }
        }
        RECORD_CLEAR => DataRecord::ClearFields {
            prefix: decoder.string()?,
        },
        RECORD_REMOVED => DataRecord::Removed,
        _ => return Err(invalid_data("tipo de registro desconhecido")),
    })
}

fn lookup<T: Copy>(table: &[T], index: u8) -> io::Result<T> {
    table
        .get(usize::from(index))
        .copied()
        .ok_or_else(|| invalid_data("código desconhecido"))
}

fn put_signed(buffer: &mut Vec<u8>, value: i64) {
    put_varint(buffer, ((value << 1) ^ (value >> 63)) as u64);
}

fn read_value(tag: u8, decoder: &mut Decoder) -> io::Result<JournalValue> {
    Ok(match tag {
        TAG_BOOL => JournalValue::Bool(decoder.byte()? != 0),
        TAG_UNSIGNED => JournalValue::Unsigned(decoder.varint()?),
        TAG_SIGNED => JournalValue::Signed(decoder.signed()?),
        TAG_FLOAT => JournalValue::Float(decoder.float()?),
        TAG_DOUBLE => JournalValue::Double(decoder.double()?),
        TAG_TEXT => JournalValue::Text(decoder.string()?),
        TAG_INTEGER_VECTOR => {
            let mut vector = [0i32; 3];
            for component in &mut vector {
                *component = decoder.signed()? as i32;
            }
            JournalValue::IntegerVector(vector)
        }
        TAG_FLOAT_VECTOR => {
            JournalValue::FloatVector([decoder.float()?, decoder.float()?, decoder.float()?])
        }
        TAG_ARRAY => {
            let element = lookup(&ELEMENTS, decoder.byte()?)?;
            let components = decoder.byte()?;
            let layout = lookup(&LAYOUTS, decoder.byte()?)?;
            let length = decoder.length()?;
            JournalValue::Array(JournalArray {
                element,
                components,
                layout,
                bytes: decoder.take(length)?.to_vec(),
            })
        }
        TAG_WINDOW => {
            let element = lookup(&ELEMENTS, decoder.byte()?)?;
            let total_bytes = decoder.varint()?;
            let offset = decoder.varint()?;
            let length = decoder.length()?;
            JournalValue::Window(ArrayWindow {
                element,
                total_bytes,
                offset,
                bytes: decoder.take(length)?.to_vec(),
            })
        }
        _ => return Err(invalid_data("tipo de valor desconhecido")),
    })
}

fn read_array_payload(decoder: &mut Decoder) -> io::Result<Payload> {
    let total_bytes = decoder.varint()?;
    if total_bytes > MAXIMUM_ARRAY_BYTES {
        return Err(invalid_data("array grande demais"));
    }
    let total_bytes = total_bytes as usize;
    let count = decoder.length()?;
    let mut ranges = Vec::new();
    for _ in 0..count {
        let offset = decoder.length()?;
        let length = decoder.length()?;
        if offset
            .checked_add(length)
            .is_none_or(|end| end > total_bytes)
        {
            return Err(invalid_data("faixa fora do array"));
        }
        let pattern_length = decoder.byte()?;
        let stored = if pattern_length == RANGE_RAW {
            length
        } else {
            usize::from(pattern_length)
        };
        ranges.push(Range {
            offset,
            length,
            pattern_length,
            bytes: decoder.take(stored)?.to_vec(),
        });
    }
    Ok(Payload::Array {
        total_bytes,
        ranges,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_round_trips() {
        let values = [
            JournalValue::Bool(true),
            JournalValue::Unsigned(u64::MAX),
            JournalValue::Signed(i64::MIN),
            JournalValue::Signed(-1),
            JournalValue::Float(-0.0),
            JournalValue::Double(1.5e300),
            JournalValue::Text("água → pedra\n".to_owned()),
            JournalValue::IntegerVector([i32::MIN, 0, i32::MAX]),
            JournalValue::FloatVector([1.0, -2.5, f32::INFINITY]),
            JournalValue::Array(JournalArray {
                element: ElementKind::I8,
                components: 2,
                layout: ArrayLayout::ChunkVoxels,
                bytes: vec![1, 2, 3, 4],
            }),
            JournalValue::Window(ArrayWindow {
                element: ElementKind::Hex32,
                total_bytes: 4096,
                offset: 64,
                bytes: vec![9; 8],
            }),
        ];
        for value in values {
            let mut buffer = Vec::new();
            put_value(&mut buffer, &value);
            let mut decoder = Decoder::new(&buffer);
            assert_eq!(read_value(scalar_tag(&value), &mut decoder).unwrap(), value);
            assert!(decoder.bytes.is_empty());
        }
    }

    #[test]
    fn every_record_round_trips() {
        let subject = SubjectId::new(SubjectKind::Chunk, "3_-1_7");
        let mut header = Vec::new();
        put_subject(&mut header, &subject);
        assert_eq!(read_subject(&mut Decoder::new(&header)).unwrap(), subject);
        assert!(read_file_header(&mut Decoder::new(&file_header())).is_ok());

        let segment = SegmentHeader {
            subject_number: 70_000,
            length: 123_456,
        };
        let mut segment_bytes = segment_header(segment);
        assert_eq!(read_segment_header(&segment_bytes).unwrap(), segment);
        segment_bytes[5] ^= 1;
        assert!(read_segment_header(&segment_bytes).is_err());

        let signature = Signature {
            tag: TAG_ARRAY,
            element: ElementKind::BlockId,
            components: 1,
            layout: ArrayLayout::ChunkVoxels,
        };
        let mut buffer = Vec::new();
        put_definition(&mut buffer, 300, "mirror.blocks", signature);
        assert_eq!(record_length(&buffer), Some(buffer.len()));
        let (record_type, body) = split_record(&buffer).unwrap();
        assert_eq!(record_type, RECORD_DEFINITION);
        let definition = read_definition(body).unwrap();
        assert_eq!(definition.identifier, 300);
        assert_eq!(definition.name, "mirror.blocks");
        assert_eq!(definition.signature, signature);

        let meta = RecordMeta {
            sequence: 88213,
            tick: 1204,
            micros: 20_113_452,
            source: JournalSource::VoxelWorker,
        };
        let mut update = Vec::new();
        put_meta(&mut update, meta);
        update.extend_from_slice(&[2, 0, TAG_BOOL, 1, 1, TAG_ARRAY]);
        update.extend_from_slice(&[128, 1, 1, 64, 64, 2, 5, 0]);
        let mut decoder = Decoder::new(&update);
        assert_eq!(read_meta(&mut decoder).unwrap(), meta);
        let DataRecord::Update(entries) = read_data_record(RECORD_UPDATE, &mut decoder).unwrap()
        else {
            panic!("esperava atualização");
        };
        assert_eq!(entries.len(), 2);
        assert!(
            matches!(&entries[1].1, Payload::Array { total_bytes: 128, ranges } if ranges[0].pattern_length == 2)
        );

        let event = [1, b'e', 1, 1, b'f', TAG_UNSIGNED, 7];
        let record = read_data_record(RECORD_EVENT, &mut Decoder::new(&event)).unwrap();
        assert!(
            matches!(record, DataRecord::Event { name, fields } if name == "e" && fields.len() == 1)
        );
        let record = read_data_record(RECORD_CLEAR, &mut Decoder::new(&[1, b'm'])).unwrap();
        assert!(matches!(record, DataRecord::ClearFields { prefix } if prefix == "m"));
        let record = read_data_record(RECORD_REMOVED, &mut Decoder::new(&[])).unwrap();
        assert!(matches!(record, DataRecord::Removed));
    }

    #[test]
    fn corrupted_and_truncated_records_are_rejected() {
        let mut buffer = Vec::new();
        let start = begin_record(&mut buffer, RECORD_REMOVED);
        buffer.extend_from_slice(&[1, 2, 3, 0]);
        end_record(&mut buffer, start);
        assert!(split_record(&buffer).is_ok());
        assert!(split_record(&buffer[..buffer.len() - 1]).is_err());
        assert!(split_record(&buffer[..2]).is_err());
        buffer[6] ^= 1;
        assert!(split_record(&buffer).is_err());
    }
}
