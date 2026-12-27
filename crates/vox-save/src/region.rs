use std::collections::BTreeMap;
use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::{Compression, Decompress, FlushDecompress, Status};

use crate::error::SaveError;

pub const REGION_CHUNK_SPAN: i32 = 16;

const REGION_MAGIC: [u8; 4] = *b"VXRG";
const REGION_FORMAT_VERSION: u32 = 1;
const HEADER_LENGTH: usize = 12;
const CHUNK_VOXEL_COUNT: u32 = 32 * 32 * 32;
const MAXIMUM_DECOMPRESSED_LENGTH: usize = 1 << 30;
const DECOMPRESSION_STEP: usize = 64 * 1024;
const SECTION_VOXEL_EDITS: u32 = 1;
const SECTION_VOXEL_ENTITIES: u32 = 2;
const SECTION_STRUCTURES: u32 = 3;
const SECTION_MOBS: u32 = 4;
const SECTION_FLUIDS: u32 = 5;
const SECTION_CHUNK_TICKS: u32 = 6;
const SECTION_PLAYER_BLOCKS: u32 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedVoxelEdit {
    pub voxel_index: u16,
    pub block: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedComponent {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedVoxelLight {
    pub intensity_scale: f32,
    pub range_scale: f32,
    pub flicker_boost: f32,
    pub active: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedVoxelEntity {
    pub world_voxel: [i32; 3],
    pub block: u32,
    pub last_simulated_tick: u64,
    pub light: Option<SavedVoxelLight>,
    pub components: Vec<SavedComponent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedStructureSpawn {
    pub rotation_yaw: u32,
    pub instance_seed: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedStructure {
    pub structure: u32,
    pub anchor: [i32; 3],
    pub last_simulated_tick: u64,
    pub spawned: Option<SavedStructureSpawn>,
    pub components: Vec<SavedComponent>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedMob {
    pub species: u32,
    pub position: [f32; 3],
    pub yaw_radians: f32,
    pub health: f32,
    pub hunger: f32,
    pub fear: f32,
    pub energy: f32,
    pub ai_phase: u16,
    pub components: Vec<SavedComponent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedFluidRun {
    pub start_index: u16,
    pub count: u16,
    pub fluid: u32,
    pub mass: u16,
    pub boundary_flags: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownSection {
    pub kind: u32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RegionData {
    pub voxel_edits: BTreeMap<[i32; 3], Vec<SavedVoxelEdit>>,
    pub voxel_entities: BTreeMap<[i32; 3], Vec<SavedVoxelEntity>>,
    pub structures: BTreeMap<[i32; 3], Vec<SavedStructure>>,
    pub mobs: BTreeMap<[i32; 3], Vec<SavedMob>>,
    pub fluids: BTreeMap<[i32; 3], Vec<SavedFluidRun>>,
    pub chunk_ticks: BTreeMap<[i32; 3], u64>,
    pub player_blocks: BTreeMap<[i32; 3], Vec<u16>>,
    pub unknown_sections: Vec<UnknownSection>,
}

struct Reader<'a> {
    bytes: &'a [u8],
}

pub fn region_of_chunk(chunk: [i32; 3]) -> [i32; 3] {
    chunk.map(|axis| axis.div_euclid(REGION_CHUNK_SPAN))
}

impl RegionData {
    pub fn is_empty(&self) -> bool {
        self.voxel_edits.is_empty()
            && self.voxel_entities.is_empty()
            && self.structures.is_empty()
            && self.mobs.is_empty()
            && self.fluids.is_empty()
            && self.chunk_ticks.is_empty()
            && self.player_blocks.is_empty()
            && self.unknown_sections.is_empty()
    }

    pub fn encode(&self) -> Result<Vec<u8>, SaveError> {
        let sections = self.encode_sections()?;
        let mut body = Vec::new();
        for (kind, bytes) in &sections {
            put_u32(&mut body, *kind);
            put_length(&mut body, bytes.len())?;
            body.extend_from_slice(bytes);
        }
        if body.len() > MAXIMUM_DECOMPRESSED_LENGTH {
            return Err(invalid_data("região maior que o limite de 1 GiB"));
        }
        let mut output = Vec::from(REGION_MAGIC);
        put_u32(&mut output, REGION_FORMAT_VERSION);
        put_length(&mut output, sections.len())?;
        let mut encoder = ZlibEncoder::new(output, Compression::fast());
        encoder
            .write_all(&body)
            .and_then(|()| encoder.finish())
            .map_err(|error| invalid_data(&format!("falha na compressão: {error}")))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, SaveError> {
        if bytes.len() < HEADER_LENGTH {
            return Err(corrupt("cabeçalho incompleto"));
        }
        let mut header = Reader { bytes };
        if header.array::<4>()? != REGION_MAGIC {
            return Err(corrupt("assinatura desconhecida"));
        }
        let version = header.u32()?;
        if version > REGION_FORMAT_VERSION {
            return Err(SaveError::UnsupportedRegionVersion { version });
        }
        if version != REGION_FORMAT_VERSION {
            return Err(corrupt("versão inválida"));
        }
        let section_count = header.u32()?;
        let body = decompress(header.bytes)?;
        let mut reader = Reader { bytes: &body };
        let mut region = Self::default();
        let mut seen_kinds = Vec::new();
        for _ in 0..section_count {
            let kind = reader.u32()?;
            let section = reader.byte_block()?;
            if (SECTION_VOXEL_EDITS..=SECTION_PLAYER_BLOCKS).contains(&kind) {
                if seen_kinds.contains(&kind) {
                    return Err(corrupt("seção repetida"));
                }
                seen_kinds.push(kind);
            }
            region.decode_section(kind, section)?;
        }
        if !reader.bytes.is_empty() {
            return Err(corrupt("bytes sobrando depois das seções"));
        }
        Ok(region)
    }

    fn encode_sections(&self) -> Result<Vec<(u32, Vec<u8>)>, SaveError> {
        let mut sections = Vec::new();
        if !self.voxel_edits.is_empty() {
            let bytes = encode_chunks(&self.voxel_edits, |output, edits| {
                let mut sorted = edits.clone();
                sorted.sort_by_key(|edit| edit.voxel_index);
                put_list(output, &sorted, put_voxel_edit)
            })?;
            sections.push((SECTION_VOXEL_EDITS, bytes));
        }
        if !self.voxel_entities.is_empty() {
            let bytes = encode_chunks(&self.voxel_entities, |output, entities| {
                put_list(output, entities, put_voxel_entity)
            })?;
            sections.push((SECTION_VOXEL_ENTITIES, bytes));
        }
        if !self.structures.is_empty() {
            let bytes = encode_chunks(&self.structures, |output, structures| {
                put_list(output, structures, put_structure)
            })?;
            sections.push((SECTION_STRUCTURES, bytes));
        }
        if !self.mobs.is_empty() {
            let bytes = encode_chunks(&self.mobs, |output, mobs| put_list(output, mobs, put_mob))?;
            sections.push((SECTION_MOBS, bytes));
        }
        if !self.fluids.is_empty() {
            let bytes = encode_chunks(&self.fluids, |output, runs| {
                put_list(output, runs, put_fluid_run)
            })?;
            sections.push((SECTION_FLUIDS, bytes));
        }
        if !self.chunk_ticks.is_empty() {
            let bytes = encode_chunks(&self.chunk_ticks, |output, tick| {
                put_u64(output, *tick);
                Ok(())
            })?;
            sections.push((SECTION_CHUNK_TICKS, bytes));
        }
        if !self.player_blocks.is_empty() {
            let bytes = encode_chunks(&self.player_blocks, |output, indices| {
                put_player_blocks(output, indices)
            })?;
            sections.push((SECTION_PLAYER_BLOCKS, bytes));
        }
        for section in &self.unknown_sections {
            if (SECTION_VOXEL_EDITS..=SECTION_PLAYER_BLOCKS).contains(&section.kind) {
                return Err(invalid_data("seção desconhecida usa um tipo conhecido"));
            }
            sections.push((section.kind, section.bytes.clone()));
        }
        Ok(sections)
    }

    fn decode_section(&mut self, kind: u32, bytes: &[u8]) -> Result<(), SaveError> {
        let mut reader = Reader { bytes };
        match kind {
            SECTION_VOXEL_EDITS => {
                self.voxel_edits = reader.chunks(|reader| reader.list(Reader::voxel_edit))?;
            }
            SECTION_VOXEL_ENTITIES => {
                self.voxel_entities = reader.chunks(|reader| reader.list(Reader::voxel_entity))?;
            }
            SECTION_STRUCTURES => {
                self.structures = reader.chunks(|reader| reader.list(Reader::structure))?;
            }
            SECTION_MOBS => self.mobs = reader.chunks(|reader| reader.list(Reader::mob))?,
            SECTION_FLUIDS => {
                self.fluids = reader.chunks(|reader| reader.list(Reader::fluid_run))?;
            }
            SECTION_CHUNK_TICKS => self.chunk_ticks = reader.chunks(Reader::u64)?,
            SECTION_PLAYER_BLOCKS => {
                self.player_blocks = reader.chunks(Reader::player_blocks)?;
            }
            _ => {
                self.unknown_sections.push(UnknownSection {
                    kind,
                    bytes: bytes.to_vec(),
                });
                return Ok(());
            }
        }
        if !reader.bytes.is_empty() {
            return Err(corrupt("bytes sobrando dentro de uma seção"));
        }
        Ok(())
    }
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], SaveError> {
        let (taken, rest) = self
            .bytes
            .split_at_checked(length)
            .ok_or_else(|| corrupt("fim inesperado dos dados"))?;
        self.bytes = rest;
        Ok(taken)
    }

    fn array<const LENGTH: usize>(&mut self) -> Result<[u8; LENGTH], SaveError> {
        let mut array = [0; LENGTH];
        array.copy_from_slice(self.take(LENGTH)?);
        Ok(array)
    }

    fn u8(&mut self) -> Result<u8, SaveError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, SaveError> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, SaveError> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, SaveError> {
        self.array().map(u64::from_le_bytes)
    }

    fn i32(&mut self) -> Result<i32, SaveError> {
        self.array().map(i32::from_le_bytes)
    }

    fn f32(&mut self) -> Result<f32, SaveError> {
        self.array().map(f32::from_le_bytes)
    }

    fn integer_vector(&mut self) -> Result<[i32; 3], SaveError> {
        Ok([self.i32()?, self.i32()?, self.i32()?])
    }

    fn float_vector(&mut self) -> Result<[f32; 3], SaveError> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }

    fn byte_block(&mut self) -> Result<&'a [u8], SaveError> {
        let length = self.u32()?;
        self.take(length as usize)
    }

    fn string(&mut self) -> Result<String, SaveError> {
        String::from_utf8(self.byte_block()?.to_vec()).map_err(|_| corrupt("texto inválido"))
    }

    fn list<Item>(
        &mut self,
        mut read: impl FnMut(&mut Self) -> Result<Item, SaveError>,
    ) -> Result<Vec<Item>, SaveError> {
        let count = self.u32()?;
        let mut items = Vec::new();
        for _ in 0..count {
            items.push(read(self)?);
        }
        Ok(items)
    }

    fn optional<Item>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<Item, SaveError>,
    ) -> Result<Option<Item>, SaveError> {
        match self.u8()? {
            0 => Ok(None),
            1 => read(self).map(Some),
            _ => Err(corrupt("marcador de valor opcional inválido")),
        }
    }

    fn chunks<Value>(
        &mut self,
        mut read: impl FnMut(&mut Self) -> Result<Value, SaveError>,
    ) -> Result<BTreeMap<[i32; 3], Value>, SaveError> {
        let count = self.u32()?;
        let mut chunks = BTreeMap::new();
        for _ in 0..count {
            let coordinate = self.integer_vector()?;
            if chunks.insert(coordinate, read(self)?).is_some() {
                return Err(corrupt("chunk repetido"));
            }
        }
        Ok(chunks)
    }

    fn voxel_edit(&mut self) -> Result<SavedVoxelEdit, SaveError> {
        let edit = SavedVoxelEdit {
            voxel_index: self.u16()?,
            block: self.u32()?,
        };
        if u32::from(edit.voxel_index) >= CHUNK_VOXEL_COUNT {
            return Err(corrupt("índice de voxel fora do chunk"));
        }
        Ok(edit)
    }

    fn component(&mut self) -> Result<SavedComponent, SaveError> {
        Ok(SavedComponent {
            name: self.string()?,
            bytes: self.byte_block()?.to_vec(),
        })
    }

    fn voxel_light(&mut self) -> Result<SavedVoxelLight, SaveError> {
        Ok(SavedVoxelLight {
            intensity_scale: self.f32()?,
            range_scale: self.f32()?,
            flicker_boost: self.f32()?,
            active: self.u32()?,
        })
    }

    fn voxel_entity(&mut self) -> Result<SavedVoxelEntity, SaveError> {
        Ok(SavedVoxelEntity {
            world_voxel: self.integer_vector()?,
            block: self.u32()?,
            last_simulated_tick: self.u64()?,
            light: self.optional(Self::voxel_light)?,
            components: self.list(Self::component)?,
        })
    }

    fn structure_spawn(&mut self) -> Result<SavedStructureSpawn, SaveError> {
        Ok(SavedStructureSpawn {
            rotation_yaw: self.u32()?,
            instance_seed: self.u32()?,
        })
    }

    fn structure(&mut self) -> Result<SavedStructure, SaveError> {
        Ok(SavedStructure {
            structure: self.u32()?,
            anchor: self.integer_vector()?,
            last_simulated_tick: self.u64()?,
            spawned: self.optional(Self::structure_spawn)?,
            components: self.list(Self::component)?,
        })
    }

    fn mob(&mut self) -> Result<SavedMob, SaveError> {
        Ok(SavedMob {
            species: self.u32()?,
            position: self.float_vector()?,
            yaw_radians: self.f32()?,
            health: self.f32()?,
            hunger: self.f32()?,
            fear: self.f32()?,
            energy: self.f32()?,
            ai_phase: self.u16()?,
            components: self.list(Self::component)?,
        })
    }

    fn fluid_run(&mut self) -> Result<SavedFluidRun, SaveError> {
        let run = SavedFluidRun {
            start_index: self.u16()?,
            count: self.u16()?,
            fluid: self.u32()?,
            mass: self.u16()?,
            boundary_flags: self.u8()?,
        };
        if !fluid_run_fits(&run) {
            return Err(corrupt("sequência de líquido fora do chunk"));
        }
        Ok(run)
    }

    fn player_blocks(&mut self) -> Result<Vec<u16>, SaveError> {
        match self.u8()? {
            0 => {
                let count = self.u32()? as usize;
                let mut indices = Vec::with_capacity(count.min(CHUNK_VOXEL_COUNT as usize));
                for _ in 0..count {
                    let index = self.u16()?;
                    if u32::from(index) >= CHUNK_VOXEL_COUNT {
                        return Err(corrupt("índice de bloco do jogador fora do chunk"));
                    }
                    indices.push(index);
                }
                Ok(indices)
            }
            1 => {
                let bitmap = self.take(4096)?;
                let mut indices = Vec::new();
                for (byte_index, &byte) in bitmap.iter().enumerate() {
                    if byte == 0 {
                        continue;
                    }
                    for bit in 0..8u8 {
                        if (byte & (1 << bit)) != 0 {
                            indices.push((byte_index * 8 + bit as usize) as u16);
                        }
                    }
                }
                Ok(indices)
            }
            _ => Err(corrupt("formato de bloco do jogador desconhecido")),
        }
    }
}

fn decompress(input: &[u8]) -> Result<Vec<u8>, SaveError> {
    let mut decompressor = Decompress::new(true);
    let mut output = Vec::new();
    loop {
        if output.len() == output.capacity() {
            let additional = output
                .len()
                .max(DECOMPRESSION_STEP)
                .min(MAXIMUM_DECOMPRESSED_LENGTH + 1 - output.len());
            output.reserve_exact(additional);
        }
        let consumed = decompressor.total_in();
        let produced = decompressor.total_out();
        let status = decompressor
            .decompress_vec(
                &input[consumed as usize..],
                &mut output,
                FlushDecompress::None,
            )
            .map_err(|_| corrupt("dados comprimidos inválidos"))?;
        if output.len() > MAXIMUM_DECOMPRESSED_LENGTH {
            return Err(corrupt("região maior que o limite de 1 GiB"));
        }
        if status == Status::StreamEnd {
            break;
        }
        if decompressor.total_in() == consumed && decompressor.total_out() == produced {
            return Err(corrupt("dados comprimidos incompletos"));
        }
    }
    if decompressor.total_in() as usize != input.len() {
        return Err(corrupt("bytes sobrando depois dos dados comprimidos"));
    }
    Ok(output)
}

fn encode_chunks<Value>(
    chunks: &BTreeMap<[i32; 3], Value>,
    mut put: impl FnMut(&mut Vec<u8>, &Value) -> Result<(), SaveError>,
) -> Result<Vec<u8>, SaveError> {
    let mut output = Vec::new();
    put_length(&mut output, chunks.len())?;
    for (coordinate, value) in chunks {
        put_integer_vector(&mut output, *coordinate);
        put(&mut output, value)?;
    }
    Ok(output)
}

fn put_list<Item>(
    output: &mut Vec<u8>,
    items: &[Item],
    put: impl Fn(&mut Vec<u8>, &Item) -> Result<(), SaveError>,
) -> Result<(), SaveError> {
    put_length(output, items.len())?;
    items.iter().try_for_each(|item| put(output, item))
}

fn put_u16(output: &mut Vec<u8>, value: u16) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(output: &mut Vec<u8>, value: u32) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn put_u64(output: &mut Vec<u8>, value: u64) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn put_f32(output: &mut Vec<u8>, value: f32) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn put_integer_vector(output: &mut Vec<u8>, vector: [i32; 3]) {
    for axis in vector {
        output.extend_from_slice(&axis.to_le_bytes());
    }
}

fn put_length(output: &mut Vec<u8>, length: usize) -> Result<(), SaveError> {
    let length = u32::try_from(length).map_err(|_| invalid_data("lista grande demais"))?;
    put_u32(output, length);
    Ok(())
}

fn put_byte_block(output: &mut Vec<u8>, bytes: &[u8]) -> Result<(), SaveError> {
    put_length(output, bytes.len())?;
    output.extend_from_slice(bytes);
    Ok(())
}

fn put_voxel_edit(output: &mut Vec<u8>, edit: &SavedVoxelEdit) -> Result<(), SaveError> {
    if u32::from(edit.voxel_index) >= CHUNK_VOXEL_COUNT {
        return Err(invalid_data("índice de voxel fora do chunk"));
    }
    put_u16(output, edit.voxel_index);
    put_u32(output, edit.block);
    Ok(())
}

fn put_component(output: &mut Vec<u8>, component: &SavedComponent) -> Result<(), SaveError> {
    put_byte_block(output, component.name.as_bytes())?;
    put_byte_block(output, &component.bytes)
}

fn put_voxel_entity(output: &mut Vec<u8>, entity: &SavedVoxelEntity) -> Result<(), SaveError> {
    put_integer_vector(output, entity.world_voxel);
    put_u32(output, entity.block);
    put_u64(output, entity.last_simulated_tick);
    output.push(u8::from(entity.light.is_some()));
    if let Some(light) = entity.light {
        put_f32(output, light.intensity_scale);
        put_f32(output, light.range_scale);
        put_f32(output, light.flicker_boost);
        put_u32(output, light.active);
    }
    put_list(output, &entity.components, put_component)
}

fn put_structure(output: &mut Vec<u8>, structure: &SavedStructure) -> Result<(), SaveError> {
    put_u32(output, structure.structure);
    put_integer_vector(output, structure.anchor);
    put_u64(output, structure.last_simulated_tick);
    output.push(u8::from(structure.spawned.is_some()));
    if let Some(spawn) = structure.spawned {
        put_u32(output, spawn.rotation_yaw);
        put_u32(output, spawn.instance_seed);
    }
    put_list(output, &structure.components, put_component)
}

fn put_mob(output: &mut Vec<u8>, mob: &SavedMob) -> Result<(), SaveError> {
    put_u32(output, mob.species);
    for value in mob.position {
        put_f32(output, value);
    }
    for value in [
        mob.yaw_radians,
        mob.health,
        mob.hunger,
        mob.fear,
        mob.energy,
    ] {
        put_f32(output, value);
    }
    put_u16(output, mob.ai_phase);
    put_list(output, &mob.components, put_component)
}

fn put_fluid_run(output: &mut Vec<u8>, run: &SavedFluidRun) -> Result<(), SaveError> {
    if !fluid_run_fits(run) {
        return Err(invalid_data("sequência de líquido fora do chunk"));
    }
    put_u16(output, run.start_index);
    put_u16(output, run.count);
    put_u32(output, run.fluid);
    put_u16(output, run.mass);
    output.push(run.boundary_flags);
    Ok(())
}

fn put_player_blocks(output: &mut Vec<u8>, indices: &[u16]) -> Result<(), SaveError> {
    let mut sorted = indices.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    for &index in &sorted {
        if u32::from(index) >= CHUNK_VOXEL_COUNT {
            return Err(invalid_data("índice de bloco do jogador fora do chunk"));
        }
    }
    if sorted.len() > 2048 {
        output.push(1);
        let mut bitmap = [0u8; 4096];
        for index in sorted {
            let idx = index as usize;
            bitmap[idx / 8] |= 1u8 << (idx % 8);
        }
        output.extend_from_slice(&bitmap);
    } else {
        output.push(0);
        put_length(output, sorted.len())?;
        for index in sorted {
            put_u16(output, index);
        }
    }
    Ok(())
}

fn fluid_run_fits(run: &SavedFluidRun) -> bool {
    u32::from(run.start_index) + u32::from(run.count) <= CHUNK_VOXEL_COUNT
}

fn corrupt(reason: &str) -> SaveError {
    SaveError::CorruptRegion {
        reason: reason.to_string(),
    }
}

fn invalid_data(reason: &str) -> SaveError {
    SaveError::InvalidRegionData {
        reason: reason.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample_region(block: u32) -> RegionData {
        let components = vec![SavedComponent {
            name: "core:inventory".to_string(),
            bytes: vec![1, 2, 3],
        }];
        let mut region = RegionData::default();
        region.voxel_edits.insert(
            [-1, 0, 3],
            vec![
                SavedVoxelEdit {
                    voxel_index: 0,
                    block,
                },
                SavedVoxelEdit {
                    voxel_index: 32767,
                    block: 0,
                },
            ],
        );
        region.voxel_entities.insert(
            [0, 0, 0],
            vec![
                SavedVoxelEntity {
                    world_voxel: [-5, 6, 7],
                    block,
                    last_simulated_tick: 9,
                    light: Some(SavedVoxelLight {
                        intensity_scale: 1.0,
                        range_scale: 2.0,
                        flicker_boost: 0.5,
                        active: 1,
                    }),
                    components: components.clone(),
                },
                SavedVoxelEntity {
                    world_voxel: [1, 1, 1],
                    block,
                    last_simulated_tick: 0,
                    light: None,
                    components: Vec::new(),
                },
            ],
        );
        region.structures.insert(
            [1, 2, 3],
            vec![
                SavedStructure {
                    structure: 2,
                    anchor: [10, -20, 30],
                    last_simulated_tick: 11,
                    spawned: Some(SavedStructureSpawn {
                        rotation_yaw: 3,
                        instance_seed: 44,
                    }),
                    components: components.clone(),
                },
                SavedStructure {
                    structure: 1,
                    anchor: [0, 0, 0],
                    last_simulated_tick: 0,
                    spawned: None,
                    components: Vec::new(),
                },
            ],
        );
        region.mobs.insert(
            [2, 0, 0],
            vec![SavedMob {
                species: 1,
                position: [1.5, 2.5, 3.5],
                yaw_radians: 0.25,
                health: 10.0,
                hunger: 0.1,
                fear: 0.2,
                energy: 0.3,
                ai_phase: 5,
                components,
            }],
        );
        region.fluids.insert(
            [0, 1, 0],
            vec![SavedFluidRun {
                start_index: 32000,
                count: 768,
                fluid: 0,
                mass: 1000,
                boundary_flags: 0b11,
            }],
        );
        region.fluids.insert([0, 2, 0], Vec::new());
        region.chunk_ticks.insert([4, 5, 6], 123);
        region
    }

    #[test]
    fn save_format_region_round_trip_of_every_section() {
        let region = sample_region(7);
        let bytes = region.encode().unwrap();
        assert_eq!(RegionData::decode(&bytes).unwrap(), region);
        assert_eq!(region.encode().unwrap(), bytes);
        let empty = RegionData::default();
        assert!(empty.is_empty());
        assert_eq!(RegionData::decode(&empty.encode().unwrap()).unwrap(), empty);
    }

    #[test]
    fn save_format_edits_are_encoded_in_voxel_order() {
        let region = sample_region(7);
        let mut reversed = region.clone();
        reversed.voxel_edits.get_mut(&[-1, 0, 3]).unwrap().reverse();
        assert_eq!(reversed.encode().unwrap(), region.encode().unwrap());
    }

    #[test]
    fn save_format_unknown_section_is_preserved() {
        let mut region = sample_region(1);
        region.unknown_sections.push(UnknownSection {
            kind: 900,
            bytes: vec![9, 8, 7],
        });
        let decoded = RegionData::decode(&region.encode().unwrap()).unwrap();
        assert_eq!(decoded, region);
        assert_eq!(decoded.encode().unwrap(), region.encode().unwrap());
        region.unknown_sections[0].kind = SECTION_MOBS;
        assert!(matches!(
            region.encode(),
            Err(SaveError::InvalidRegionData { .. })
        ));
    }

    #[test]
    fn save_format_future_region_version_is_its_own_error() {
        let mut bytes = sample_region(1).encode().unwrap();
        bytes[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert!(matches!(
            RegionData::decode(&bytes),
            Err(SaveError::UnsupportedRegionVersion { version: 2 })
        ));
    }

    #[test]
    fn save_format_truncation_at_every_length_fails_without_panic() {
        let bytes = sample_region(1).encode().unwrap();
        for length in 0..bytes.len() {
            assert!(RegionData::decode(&bytes[..length]).is_err(), "{length}");
        }
        let mut extended = bytes.clone();
        extended.push(0);
        assert!(RegionData::decode(&extended).is_err());
        for position in 0..bytes.len() {
            let mut damaged = bytes.clone();
            damaged[position] ^= 0xFF;
            let _ = RegionData::decode(&damaged);
        }
    }

    #[test]
    fn save_format_truncated_section_body_fails_without_panic() {
        let sections = sample_region(1).encode_sections().unwrap();
        for (kind, bytes) in sections {
            for length in 0..bytes.len() {
                let mut region = RegionData::default();
                assert!(region.decode_section(kind, &bytes[..length]).is_err());
            }
            let mut huge = bytes.clone();
            huge[..4].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(RegionData::default().decode_section(kind, &huge).is_err());
        }
    }

    #[test]
    fn save_format_out_of_chunk_indices_are_rejected() {
        let mut region = RegionData::default();
        region.voxel_edits.insert(
            [0, 0, 0],
            vec![SavedVoxelEdit {
                voxel_index: 32768,
                block: 0,
            }],
        );
        assert!(region.encode().is_err());
        let mut region = RegionData::default();
        region.fluids.insert(
            [0, 0, 0],
            vec![SavedFluidRun {
                start_index: 32767,
                count: 2,
                fluid: 0,
                mass: 0,
                boundary_flags: 0,
            }],
        );
        assert!(region.encode().is_err());
        let mut bytes = Vec::new();
        put_u16(&mut bytes, 32768);
        put_u32(&mut bytes, 0);
        assert!(Reader { bytes: &bytes }.voxel_edit().is_err());
    }

    #[test]
    fn save_format_region_of_negative_chunk() {
        assert_eq!(region_of_chunk([0, 15, 16]), [0, 0, 1]);
        assert_eq!(region_of_chunk([-1, -16, -17]), [-1, -1, -2]);
    }

    #[test]
    fn save_format_player_blocks_round_trip_and_absent_section() {
        let mut region = RegionData::default();
        region.player_blocks.insert([1, 2, 3], vec![4, 17, 2500]);
        let encoded = region.encode().unwrap();
        let decoded = RegionData::decode(&encoded).unwrap();
        assert_eq!(decoded.player_blocks, region.player_blocks);

        let empty = RegionData::default();
        let empty_encoded = empty.encode().unwrap();
        let empty_decoded = RegionData::decode(&empty_encoded).unwrap();
        assert!(empty_decoded.player_blocks.is_empty());
    }
}
