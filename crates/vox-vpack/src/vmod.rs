use core::mem::size_of;

use thiserror::Error;

use crate::format::fnv1a_64;

pub const VMOD_MAGIC: [u8; 4] = *b"VMOD";
pub const VMOD_VERSION: u32 = 1;
pub const VMOD_HEADER_BYTES: usize = 80;
pub const VMOD_TOC_ENTRY_BYTES: usize = 48;
pub const WASM_MAGIC: [u8; 4] = [0x00, 0x61, 0x73, 0x6D];

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VmodEntryKind {
    Manifest = 0,
    BlockJson = 1,
    OverrideJson = 2,
    BiomeJson = 3,
    EmitterJson = 4,
    MeshJson = 5,
    MeshVmesh = 6,
    TexturePng = 7,
    StructureJson = 8,
    WasmModule = 9,
    ScriptSource = 10,
    WorldgenSlang = 11,
    WorldgenGraph = 12,
    EcsWasmModule = 13,
    EcsScriptSource = 14,
    MobJson = 15,
    MobRigJson = 16,
    BlockbenchModel = 17,
    EcsComponentJson = 18,
    EcsSystemJson = 19,
    FluidJson = 20,
    VegetationJson = 21,
    ParticleJson = 22,
    UiScreenJson = 23,
    UiStyleJson = 24,
    UiPatchJson = 25,
    UiTexturePng = 26,
    UiFont = 27,
    OreJson = 28,
    SoundJson = 29,
    AcousticMaterialJson = 30,
    SoundPatchJson = 31,
    AudioZoneJson = 32,
    SoundAssetOgg = 33,
}

impl VmodEntryKind {
    pub fn from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Manifest),
            1 => Some(Self::BlockJson),
            2 => Some(Self::OverrideJson),
            3 => Some(Self::BiomeJson),
            4 => Some(Self::EmitterJson),
            5 => Some(Self::MeshJson),
            6 => Some(Self::MeshVmesh),
            7 => Some(Self::TexturePng),
            8 => Some(Self::StructureJson),
            9 => Some(Self::WasmModule),
            10 => Some(Self::ScriptSource),
            11 => Some(Self::WorldgenSlang),
            12 => Some(Self::WorldgenGraph),
            13 => Some(Self::EcsWasmModule),
            14 => Some(Self::EcsScriptSource),
            15 => Some(Self::MobJson),
            16 => Some(Self::MobRigJson),
            17 => Some(Self::BlockbenchModel),
            18 => Some(Self::EcsComponentJson),
            19 => Some(Self::EcsSystemJson),
            20 => Some(Self::FluidJson),
            21 => Some(Self::VegetationJson),
            22 => Some(Self::ParticleJson),
            23 => Some(Self::UiScreenJson),
            24 => Some(Self::UiStyleJson),
            25 => Some(Self::UiPatchJson),
            26 => Some(Self::UiTexturePng),
            27 => Some(Self::UiFont),
            28 => Some(Self::OreJson),
            29 => Some(Self::SoundJson),
            30 => Some(Self::AcousticMaterialJson),
            31 => Some(Self::SoundPatchJson),
            32 => Some(Self::AudioZoneJson),
            33 => Some(Self::SoundAssetOgg),
            _ => None,
        }
    }
}

pub fn has_wasm_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[0..4] == WASM_MAGIC
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmodInputEntry<'a> {
    pub kind: VmodEntryKind,
    pub path: &'a str,
    pub data: &'a [u8],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmodEntry {
    pub kind: VmodEntryKind,
    pub path: String,
    pub data: Vec<u8>,
    pub content_hash: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmodArchive {
    pub mod_id: String,
    pub mod_version: String,
    pub flags: u32,
    pub entries: Vec<VmodEntry>,
}

#[derive(Debug, Error)]
pub enum VmodError {
    #[error("mod_id invalido: '{0}'")]
    InvalidModId(String),
    #[error("arquivo .vmod truncado")]
    Truncated,
    #[error("magic .vmod invalido")]
    InvalidMagic,
    #[error("versao .vmod nao suportada: {0}")]
    UnsupportedVersion(u32),
    #[error("tamanho .vmod divergente: arquivo={actual} header={expected}")]
    SizeMismatch { actual: usize, expected: u64 },
    #[error("CRC32 .vmod invalido: calculado=0x{computed:08X} esperado=0x{expected:08X}")]
    CrcMismatch { computed: u32, expected: u32 },
    #[error("intervalo fora dos limites do arquivo .vmod: {0}")]
    OutOfBounds(&'static str),
    #[error("tipo de entrada .vmod desconhecido: {0}")]
    UnknownEntryKind(u32),
    #[error("UTF-8 invalido no arquivo .vmod: {0}")]
    InvalidUtf8(#[from] std::string::FromUtf8Error),
}

struct TocRecord {
    kind: u32,
    path_offset: u64,
    path_length: u64,
    data_offset: u64,
    data_size: u64,
    content_hash: u64,
}

pub fn is_valid_mod_id(mod_id: &str) -> bool {
    if mod_id.is_empty() || mod_id.len() > 64 || mod_id == "builtin" {
        return false;
    }
    mod_id
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

pub fn vmod_encode(
    mod_id: &str,
    mod_version: &str,
    entries: &[VmodInputEntry<'_>],
) -> Result<Vec<u8>, VmodError> {
    if !is_valid_mod_id(mod_id) {
        return Err(VmodError::InvalidModId(mod_id.to_string()));
    }

    let toc_offset = VMOD_HEADER_BYTES as u64;
    let toc_size = (entries.len() as u64) * (VMOD_TOC_ENTRY_BYTES as u64);
    let data_offset = align_up_16(toc_offset + toc_size);

    let mut cursor = data_offset;
    let mod_id_offset = cursor;
    cursor = align_up_16(cursor + mod_id.len() as u64);
    let mod_version_offset = cursor;
    cursor = align_up_16(cursor + mod_version.len() as u64);

    let mut toc_records = Vec::with_capacity(entries.len());
    for entry in entries {
        let path_offset = cursor;
        cursor = align_up_16(cursor + entry.path.len() as u64);
        let entry_data_offset = cursor;
        cursor = align_up_16(cursor + entry.data.len() as u64);
        toc_records.push(TocRecord {
            kind: entry.kind as u32,
            path_offset,
            path_length: entry.path.len() as u64,
            data_offset: entry_data_offset,
            data_size: entry.data.len() as u64,
            content_hash: fnv1a_64(entry.data),
        });
    }

    let total_size = cursor;
    let mut output = vec![0u8; total_size as usize];

    for (index, record) in toc_records.iter().enumerate() {
        let base = (toc_offset as usize) + index * VMOD_TOC_ENTRY_BYTES;
        write_u32_le(&mut output, base, record.kind);
        write_u32_le(&mut output, base + 4, 0);
        write_u64_le(&mut output, base + 8, record.path_offset);
        write_u64_le(&mut output, base + 16, record.path_length);
        write_u64_le(&mut output, base + 24, record.data_offset);
        write_u64_le(&mut output, base + 32, record.data_size);
        write_u64_le(&mut output, base + 40, record.content_hash);
    }

    output[mod_id_offset as usize..(mod_id_offset as usize + mod_id.len())]
        .copy_from_slice(mod_id.as_bytes());
    output[mod_version_offset as usize..(mod_version_offset as usize + mod_version.len())]
        .copy_from_slice(mod_version.as_bytes());

    for (entry, record) in entries.iter().zip(toc_records.iter()) {
        let path_start = record.path_offset as usize;
        output[path_start..path_start + entry.path.len()].copy_from_slice(entry.path.as_bytes());
        let data_start = record.data_offset as usize;
        output[data_start..data_start + entry.data.len()].copy_from_slice(entry.data);
    }

    let payload_crc32 = crc32fast::hash(&output[VMOD_HEADER_BYTES..]);

    output[0..4].copy_from_slice(&VMOD_MAGIC);
    write_u32_le(&mut output, 4, VMOD_VERSION);
    write_u32_le(&mut output, 8, 0);
    write_u32_le(&mut output, 12, payload_crc32);
    write_u64_le(&mut output, 16, mod_id_offset);
    write_u64_le(&mut output, 24, mod_id.len() as u64);
    write_u64_le(&mut output, 32, mod_version_offset);
    write_u64_le(&mut output, 40, mod_version.len() as u64);
    write_u64_le(&mut output, 48, entries.len() as u64);
    write_u64_le(&mut output, 56, toc_offset);
    write_u64_le(&mut output, 64, data_offset);
    write_u64_le(&mut output, 72, total_size);

    Ok(output)
}

pub fn vmod_decode(raw_bytes: &[u8]) -> Result<VmodArchive, VmodError> {
    if raw_bytes.len() < VMOD_HEADER_BYTES {
        return Err(VmodError::Truncated);
    }
    if raw_bytes[0..4] != VMOD_MAGIC {
        return Err(VmodError::InvalidMagic);
    }
    let version = read_u32_le(raw_bytes, 4);
    if version != VMOD_VERSION {
        return Err(VmodError::UnsupportedVersion(version));
    }
    let flags = read_u32_le(raw_bytes, 8);
    let payload_crc32 = read_u32_le(raw_bytes, 12);
    let mod_id_offset = read_u64_le(raw_bytes, 16);
    let mod_id_length = read_u64_le(raw_bytes, 24);
    let mod_version_offset = read_u64_le(raw_bytes, 32);
    let mod_version_length = read_u64_le(raw_bytes, 40);
    let entry_count = read_u64_le(raw_bytes, 48);
    let toc_offset = read_u64_le(raw_bytes, 56);
    let total_size = read_u64_le(raw_bytes, 72);

    if total_size != raw_bytes.len() as u64 {
        return Err(VmodError::SizeMismatch {
            actual: raw_bytes.len(),
            expected: total_size,
        });
    }

    let computed_crc = crc32fast::hash(&raw_bytes[VMOD_HEADER_BYTES..]);
    if computed_crc != payload_crc32 {
        return Err(VmodError::CrcMismatch {
            computed: computed_crc,
            expected: payload_crc32,
        });
    }

    let mod_id_slice = checked_slice(raw_bytes, mod_id_offset, mod_id_length, "mod_id")?;
    let mod_version_slice = checked_slice(
        raw_bytes,
        mod_version_offset,
        mod_version_length,
        "mod_version",
    )?;
    let toc_byte_length = entry_count
        .checked_mul(VMOD_TOC_ENTRY_BYTES as u64)
        .ok_or(VmodError::OutOfBounds("toc_overflow"))?;
    let _ = checked_slice(raw_bytes, toc_offset, toc_byte_length, "toc")?;

    let mod_id = String::from_utf8(mod_id_slice.to_vec())?;
    let mod_version = String::from_utf8(mod_version_slice.to_vec())?;

    let mut entries = Vec::with_capacity(entry_count as usize);
    for index in 0..entry_count as usize {
        let base = (toc_offset as usize) + index * VMOD_TOC_ENTRY_BYTES;
        let kind_raw = read_u32_le(raw_bytes, base);
        let kind =
            VmodEntryKind::from_u32(kind_raw).ok_or(VmodError::UnknownEntryKind(kind_raw))?;
        let path_offset = read_u64_le(raw_bytes, base + 8);
        let path_length = read_u64_le(raw_bytes, base + 16);
        let data_offset = read_u64_le(raw_bytes, base + 24);
        let data_size = read_u64_le(raw_bytes, base + 32);
        let content_hash = read_u64_le(raw_bytes, base + 40);

        let path_slice = checked_slice(raw_bytes, path_offset, path_length, "entry_path")?;
        let data_slice = checked_slice(raw_bytes, data_offset, data_size, "entry_data")?;
        let path = String::from_utf8(path_slice.to_vec())?;

        entries.push(VmodEntry {
            kind,
            path,
            data: data_slice.to_vec(),
            content_hash,
        });
    }

    Ok(VmodArchive {
        mod_id,
        mod_version,
        flags,
        entries,
    })
}

fn align_up_16(value: u64) -> u64 {
    (value + 15) & !15
}

fn checked_slice<'a>(
    buffer: &'a [u8],
    offset: u64,
    length: u64,
    label: &'static str,
) -> Result<&'a [u8], VmodError> {
    let end = offset
        .checked_add(length)
        .ok_or(VmodError::OutOfBounds(label))?;
    if end > buffer.len() as u64 {
        return Err(VmodError::OutOfBounds(label));
    }
    Ok(&buffer[offset as usize..end as usize])
}

fn read_u32_le(buffer: &[u8], offset: usize) -> u32 {
    let mut bytes = [0u8; size_of::<u32>()];
    bytes.copy_from_slice(&buffer[offset..offset + 4]);
    u32::from_le_bytes(bytes)
}

fn read_u64_le(buffer: &[u8], offset: usize) -> u64 {
    let mut bytes = [0u8; size_of::<u64>()];
    bytes.copy_from_slice(&buffer[offset..offset + 8]);
    u64::from_le_bytes(bytes)
}

fn write_u32_le(buffer: &mut [u8], offset: usize, value: u32) {
    buffer[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64_le(buffer: &mut [u8], offset: usize, value: u64) {
    buffer[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn vmod_roundtrip_and_crc_validation() {
        let manifest = br#"{"id":"demo_mod","name":"Demo","version":"0.1.0","dependencies":[]}"#;
        let block = br#"{"name":"pedra_azul","mesh":"builtin:cube","texture":"stone"}"#;
        let inputs = [
            VmodInputEntry {
                kind: VmodEntryKind::Manifest,
                path: "mod.json",
                data: manifest,
            },
            VmodInputEntry {
                kind: VmodEntryKind::BlockJson,
                path: "blocks/pedra_azul.json",
                data: block,
            },
        ];

        let encoded = vmod_encode("demo_mod", "0.1.0", &inputs).expect("encode deve funcionar");
        let decoded = vmod_decode(&encoded).expect("decode deve funcionar");
        assert_eq!(decoded.mod_id, "demo_mod");
        assert_eq!(decoded.mod_version, "0.1.0");
        assert_eq!(decoded.entries.len(), 2);
        assert_eq!(decoded.entries[0].kind, VmodEntryKind::Manifest);
        assert_eq!(decoded.entries[1].path, "blocks/pedra_azul.json");
        assert_eq!(decoded.entries[1].data, block);

        let mut corrupted = encoded.clone();
        let last_index = corrupted.len() - 1;
        corrupted[last_index] ^= 0x55;
        assert!(matches!(
            vmod_decode(&corrupted),
            Err(VmodError::CrcMismatch { .. })
        ));
    }

    #[test]
    fn vmod_decodes_real_core_vmod() {
        let core_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/mods/core.vmod");
        if !core_path.exists() {
            return;
        }
        let raw_bytes = std::fs::read(&core_path).expect("falha ao ler core.vmod");
        let archive = vmod_decode(&raw_bytes).expect("core.vmod deve decodificar");
        assert_eq!(archive.mod_id, "core");
        assert!(!archive.entries.is_empty());
        assert!(
            archive
                .entries
                .iter()
                .any(|entry| entry.kind == VmodEntryKind::Manifest && entry.path == "mod.json")
        );
    }
}
