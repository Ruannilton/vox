use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const WASM_MAGIC: [u8; 4] = [0x00, 0x61, 0x73, 0x6D];
const VXRF_MAGIC: [u8; 4] = *b"VXRF";
const VXRF_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReflectFieldKind {
    U8 = 1,
    I8 = 2,
    U16 = 3,
    I16 = 4,
    U32 = 5,
    I32 = 6,
    U64 = 7,
    I64 = 8,
    F32 = 9,
    F64 = 10,
    Bool = 11,
    Vec2F32 = 12,
    Vec3F32 = 13,
    Vec4F32 = 14,
    Vec3I32 = 15,
}

impl ReflectFieldKind {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::U8),
            2 => Some(Self::I8),
            3 => Some(Self::U16),
            4 => Some(Self::I16),
            5 => Some(Self::U32),
            6 => Some(Self::I32),
            7 => Some(Self::U64),
            8 => Some(Self::I64),
            9 => Some(Self::F32),
            10 => Some(Self::F64),
            11 => Some(Self::Bool),
            12 => Some(Self::Vec2F32),
            13 => Some(Self::Vec3F32),
            14 => Some(Self::Vec4F32),
            15 => Some(Self::Vec3I32),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflectedFieldSchema {
    pub name: String,
    pub kind: ReflectFieldKind,
    pub offset: u16,
    pub size: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflectedComponentSchema {
    pub name: String,
    pub size: u32,
    pub align: u32,
    pub fields: Vec<ReflectedFieldSchema>,
}

pub fn parse_wasm_reflection(wasm_bytes: &[u8]) -> Vec<ReflectedComponentSchema> {
    if wasm_bytes.len() < 8 || wasm_bytes[0..4] != WASM_MAGIC {
        return Vec::new();
    }
    let mut schemas = Vec::new();
    let mut cursor = 8usize;
    while cursor < wasm_bytes.len() {
        let section_id = wasm_bytes[cursor];
        cursor += 1;
        let Some((section_len, next)) = read_leb128_u32(wasm_bytes, cursor) else {
            break;
        };
        cursor = next;
        let section_end = cursor.saturating_add(section_len as usize);
        if section_end > wasm_bytes.len() {
            break;
        }
        if section_id == 0 {
            let section_data = &wasm_bytes[cursor..section_end];
            if let Some((name_len, name_start)) = read_leb128_u32(section_data, 0) {
                let name_end = name_start.saturating_add(name_len as usize);
                if name_end <= section_data.len()
                    && &section_data[name_start..name_end] == b"vox_reflect"
                {
                    parse_vxrf_stream(&section_data[name_end..], &mut schemas);
                }
            }
        }
        cursor = section_end;
    }
    schemas
}

pub fn parse_vxrf_stream(bytes: &[u8], out: &mut Vec<ReflectedComponentSchema>) {
    let mut cursor = 0usize;
    while cursor + 12 <= bytes.len() {
        if bytes[cursor..cursor + 4] != VXRF_MAGIC {
            break;
        }
        let Some(version_bytes) = bytes
            .get(cursor + 4..cursor + 8)
            .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
        else {
            break;
        };
        let Some(count_bytes) = bytes
            .get(cursor + 8..cursor + 12)
            .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
        else {
            break;
        };
        let version = u32::from_le_bytes(version_bytes);
        let count = u32::from_le_bytes(count_bytes);
        cursor += 12;
        if version != VXRF_VERSION {
            break;
        }
        for _ in 0..count {
            let Some((schema, next)) = parse_single_component(bytes, cursor) else {
                return;
            };
            out.push(schema);
            cursor = next;
        }
    }
}

pub fn serialize_component_json(
    schema: &ReflectedComponentSchema,
    json_value: &Value,
) -> Result<Vec<u8>, String> {
    let obj = json_value
        .as_object()
        .ok_or_else(|| format!("componente '{}' deve ser um objeto JSON", schema.name))?;
    let mut out = vec![0u8; schema.size as usize];
    let field_map: HashMap<&str, &ReflectedFieldSchema> = schema
        .fields
        .iter()
        .map(|field| (field.name.as_str(), field))
        .collect();

    for (key, value) in obj {
        let field = field_map
            .get(key.as_str())
            .ok_or_else(|| format!("campo desconhecido '{}' em '{}'", key, schema.name))?;
        let off = field.offset as usize;
        let sz = field.size as usize;
        if off + sz > out.len() {
            return Err(format!("offset fora dos limites em '{}'", schema.name));
        }
        write_field_value(&mut out[off..off + sz], field.kind, value, key)?;
    }
    Ok(out)
}

fn parse_single_component(
    bytes: &[u8],
    mut cursor: usize,
) -> Option<(ReflectedComponentSchema, usize)> {
    if cursor + 2 > bytes.len() {
        return None;
    }
    let name_len = u16::from_le_bytes(bytes[cursor..cursor + 2].try_into().ok()?) as usize;
    cursor += 2;
    if cursor + name_len + 10 > bytes.len() {
        return None;
    }
    let name = std::str::from_utf8(&bytes[cursor..cursor + name_len])
        .ok()?
        .to_owned();
    cursor += name_len;
    let size = u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().ok()?);
    let align = u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().ok()?);
    let field_count = u16::from_le_bytes(bytes[cursor + 8..cursor + 10].try_into().ok()?) as usize;
    cursor += 10;

    let mut fields = Vec::with_capacity(field_count);
    for _ in 0..field_count {
        if cursor + 2 > bytes.len() {
            return None;
        }
        let flen = u16::from_le_bytes(bytes[cursor..cursor + 2].try_into().ok()?) as usize;
        cursor += 2;
        if cursor + flen + 6 > bytes.len() {
            return None;
        }
        let fname = std::str::from_utf8(&bytes[cursor..cursor + flen])
            .ok()?
            .to_owned();
        cursor += flen;
        let kind = ReflectFieldKind::from_u8(bytes[cursor])?;
        let offset = u16::from_le_bytes(bytes[cursor + 2..cursor + 4].try_into().ok()?);
        let fsize = u16::from_le_bytes(bytes[cursor + 4..cursor + 6].try_into().ok()?);
        cursor += 6;
        fields.push(ReflectedFieldSchema {
            name: fname,
            kind,
            offset,
            size: fsize,
        });
    }

    Some((
        ReflectedComponentSchema {
            name,
            size,
            align,
            fields,
        },
        cursor,
    ))
}

fn write_field_value(
    dst: &mut [u8],
    kind: ReflectFieldKind,
    value: &Value,
    field_name: &str,
) -> Result<(), String> {
    match kind {
        ReflectFieldKind::U8 => {
            dst[0] = value
                .as_u64()
                .ok_or_else(|| format!("campo '{}' espera u8", field_name))? as u8;
        }
        ReflectFieldKind::I8 => {
            dst[0] = (value
                .as_i64()
                .ok_or_else(|| format!("campo '{}' espera i8", field_name))? as i8)
                as u8;
        }
        ReflectFieldKind::U16 => {
            let v = value
                .as_u64()
                .ok_or_else(|| format!("campo '{}' espera u16", field_name))? as u16;
            dst.copy_from_slice(&v.to_le_bytes());
        }
        ReflectFieldKind::I16 => {
            let v = value
                .as_i64()
                .ok_or_else(|| format!("campo '{}' espera i16", field_name))? as i16;
            dst.copy_from_slice(&v.to_le_bytes());
        }
        ReflectFieldKind::U32 => {
            let v = value
                .as_u64()
                .ok_or_else(|| format!("campo '{}' espera u32", field_name))? as u32;
            dst.copy_from_slice(&v.to_le_bytes());
        }
        ReflectFieldKind::I32 => {
            let v = value
                .as_i64()
                .ok_or_else(|| format!("campo '{}' espera i32", field_name))? as i32;
            dst.copy_from_slice(&v.to_le_bytes());
        }
        ReflectFieldKind::U64 => {
            let v = value
                .as_u64()
                .ok_or_else(|| format!("campo '{}' espera u64", field_name))?;
            dst.copy_from_slice(&v.to_le_bytes());
        }
        ReflectFieldKind::I64 => {
            let v = value
                .as_i64()
                .ok_or_else(|| format!("campo '{}' espera i64", field_name))?;
            dst.copy_from_slice(&v.to_le_bytes());
        }
        ReflectFieldKind::F32 => {
            let v = value
                .as_f64()
                .ok_or_else(|| format!("campo '{}' espera f32", field_name))? as f32;
            dst.copy_from_slice(&v.to_le_bytes());
        }
        ReflectFieldKind::F64 => {
            let v = value
                .as_f64()
                .ok_or_else(|| format!("campo '{}' espera f64", field_name))?;
            dst.copy_from_slice(&v.to_le_bytes());
        }
        ReflectFieldKind::Bool => {
            let v = value
                .as_bool()
                .ok_or_else(|| format!("campo '{}' espera bool", field_name))?;
            dst[0] = u8::from(v);
        }
        ReflectFieldKind::Vec2F32 | ReflectFieldKind::Vec3F32 | ReflectFieldKind::Vec4F32 => {
            let arr = value
                .as_array()
                .ok_or_else(|| format!("campo '{}' espera array de floats", field_name))?;
            let expected = dst.len() / 4;
            if arr.len() != expected {
                return Err(format!("campo '{}' espera {} elementos", field_name, expected));
            }
            for (idx, item) in arr.iter().enumerate() {
                let v = item
                    .as_f64()
                    .ok_or_else(|| format!("elemento {} de '{}' espera f32", idx, field_name))?
                    as f32;
                dst[idx * 4..idx * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        ReflectFieldKind::Vec3I32 => {
            let arr = value
                .as_array()
                .ok_or_else(|| format!("campo '{}' espera [i32; 3]", field_name))?;
            if arr.len() != 3 {
                return Err(format!("campo '{}' espera 3 elementos", field_name));
            }
            for (idx, item) in arr.iter().enumerate() {
                let v = item
                    .as_i64()
                    .ok_or_else(|| format!("elemento {} de '{}' espera i32", idx, field_name))?
                    as i32;
                dst[idx * 4..idx * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    Ok(())
}

fn read_leb128_u32(bytes: &[u8], mut cursor: usize) -> Option<(u32, usize)> {
    let mut result = 0u32;
    let mut shift = 0u32;
    for _ in 0..5 {
        let byte = *bytes.get(cursor)?;
        cursor += 1;
        result |= ((byte & 0x7F) as u32) << shift;
        if (byte & 0x80) == 0 {
            return Some((result, cursor));
        }
        shift += 7;
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parse_vxrf_and_serialize_json_to_repr_c_bytes() {
        let mut blob = Vec::new();
        blob.extend_from_slice(&VXRF_MAGIC);
        blob.extend_from_slice(&VXRF_VERSION.to_le_bytes());
        blob.extend_from_slice(&1u32.to_le_bytes());
        let name = b"meu_mod:heat";
        blob.extend_from_slice(&(name.len() as u16).to_le_bytes());
        blob.extend_from_slice(name);
        blob.extend_from_slice(&8u32.to_le_bytes());
        blob.extend_from_slice(&4u32.to_le_bytes());
        blob.extend_from_slice(&2u16.to_le_bytes());
        let f1 = b"temp";
        blob.extend_from_slice(&(f1.len() as u16).to_le_bytes());
        blob.extend_from_slice(f1);
        blob.push(ReflectFieldKind::F32 as u8);
        blob.push(0);
        blob.extend_from_slice(&0u16.to_le_bytes());
        blob.extend_from_slice(&4u16.to_le_bytes());
        let f2 = b"active";
        blob.extend_from_slice(&(f2.len() as u16).to_le_bytes());
        blob.extend_from_slice(f2);
        blob.push(ReflectFieldKind::Bool as u8);
        blob.push(0);
        blob.extend_from_slice(&4u16.to_le_bytes());
        blob.extend_from_slice(&1u16.to_le_bytes());

        let mut parsed = Vec::new();
        parse_vxrf_stream(&blob, &mut parsed);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "meu_mod:heat");
        assert_eq!(parsed[0].fields.len(), 2);

        let bytes = serialize_component_json(&parsed[0], &json!({ "temp": 42.5, "active": true }))
            .unwrap();
        assert_eq!(bytes.len(), 8);
        assert_eq!(f32::from_le_bytes(bytes[0..4].try_into().unwrap()), 42.5);
        assert_eq!(bytes[4], 1);
    }
}
