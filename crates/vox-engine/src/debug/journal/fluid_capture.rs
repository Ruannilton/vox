use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use vox_journal::{ElementKind, JournalChange, JournalFields, JournalSource, JournalWriter};

use crate::voxel_fluid::{FluidChunkStorage, FluidDensePage, FluidManager};
use crate::voxel_types::ChunkCoordinate;

use super::ecs_capture::chunk_subject;
use super::fields::{chunk_array, field, linear_array, text_fields};

const FLUID_PREFIX: &str = "fluid.";

#[derive(Default)]
pub(crate) struct FluidCapture {
    last_tick: Option<u64>,
    chunks: HashMap<ChunkCoordinate, FluidSignature>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FluidSignature {
    Empty,
    Drained,
    UniformStatic {
        fluid_id: u8,
        surface_local_y: u8,
        body_id: u32,
        is_open_ocean: bool,
    },
    Dense {
        content_fingerprint: u64,
    },
    Absent {
        dormant: bool,
    },
}

impl FluidCapture {
    pub(crate) fn capture_active(&mut self, fluid: &FluidManager) {
        let Some(session) = super::active() else {
            return;
        };
        self.capture(&session.writer, session.current_tick(), fluid);
    }

    pub(crate) fn capture_final(&mut self, fluid: &FluidManager) {
        let Some(session) = super::active() else {
            return;
        };
        self.last_tick = None;
        self.capture(&session.writer, session.current_tick(), fluid);
    }

    fn capture(&mut self, writer: &JournalWriter, tick: u64, fluid: &FluidManager) {
        let _zone = vox_tracy::zone_span("journal_fluid");
        let is_new_tick = self.last_tick != Some(tick);
        self.last_tick = Some(tick);

        let departed: Vec<ChunkCoordinate> = self
            .chunks
            .iter()
            .filter(|(coordinate, signature)| {
                !matches!(signature, FluidSignature::Absent { .. })
                    && !fluid.chunks.contains_key(*coordinate)
            })
            .map(|(&coordinate, _)| coordinate)
            .collect();
        for coordinate in departed {
            let signature = FluidSignature::Absent {
                dormant: fluid.dormant_store.contains_chunk(coordinate),
            };
            self.write_chunk(writer, tick, coordinate, signature, None);
        }

        for (&coordinate, &storage) in &fluid.chunks {
            let page = match storage {
                FluidChunkStorage::Dense(page_index) => Some(&fluid.pages[page_index]),
                _ => None,
            };
            let previous_is_dense = matches!(
                self.chunks.get(&coordinate),
                Some(FluidSignature::Dense { .. })
            );
            if page.is_some()
                && previous_is_dense
                && !is_new_tick
                && !fluid.dirty_chunks.contains(&coordinate)
            {
                continue;
            }
            let signature = match storage {
                FluidChunkStorage::Empty => FluidSignature::Empty,
                FluidChunkStorage::Drained => FluidSignature::Drained,
                FluidChunkStorage::UniformStatic {
                    fluid_id,
                    surface_local_y,
                    body_id,
                    is_open_ocean,
                } => FluidSignature::UniformStatic {
                    fluid_id,
                    surface_local_y,
                    body_id,
                    is_open_ocean,
                },
                FluidChunkStorage::Dense(page_index) => FluidSignature::Dense {
                    content_fingerprint: content_fingerprint(&fluid.pages[page_index]),
                },
            };
            self.write_chunk(writer, tick, coordinate, signature, page);
        }
    }

    fn write_chunk(
        &mut self,
        writer: &JournalWriter,
        tick: u64,
        coordinate: ChunkCoordinate,
        signature: FluidSignature,
        page: Option<&FluidDensePage>,
    ) {
        let previous = self.chunks.insert(coordinate, signature);
        if previous == Some(signature) {
            return;
        }
        let subject = chunk_subject(coordinate);
        let stays_dense = matches!(
            (previous, signature),
            (
                Some(FluidSignature::Dense { .. }),
                FluidSignature::Dense { .. }
            )
        );
        if previous.is_some() && !stays_dense {
            writer.submit(
                subject.clone(),
                JournalSource::FluidWorker,
                tick,
                JournalChange::ClearFields {
                    prefix: Cow::Borrowed(FLUID_PREFIX),
                },
            );
        }
        writer.submit(
            subject,
            JournalSource::FluidWorker,
            tick,
            JournalChange::Update(storage_fields(signature, page)),
        );
    }
}

fn content_fingerprint(page: &FluidDensePage) -> u64 {
    let mut hasher = DefaultHasher::new();
    page.fluid_id.as_slice().hash(&mut hasher);
    bytemuck::cast_slice::<u16, u8>(page.mass.as_slice()).hash(&mut hasher);
    bytemuck::cast_slice::<[i8; 2], u8>(page.flow_xz.as_slice()).hash(&mut hasher);
    page.active_bricks.hash(&mut hasher);
    hasher.finish()
}

fn storage_fields(signature: FluidSignature, page: Option<&FluidDensePage>) -> JournalFields {
    let storage = match signature {
        FluidSignature::Empty => "Empty",
        FluidSignature::Drained => "Drained",
        FluidSignature::UniformStatic { .. } => "UniformStatic",
        FluidSignature::Dense { .. } => "Dense",
        FluidSignature::Absent { dormant: true } => "Dormant",
        FluidSignature::Absent { dormant: false } => "Released",
    };
    let mut fields = text_fields([("fluid.storage".to_owned(), storage.to_owned())]);
    if let FluidSignature::UniformStatic {
        fluid_id,
        surface_local_y,
        body_id,
        is_open_ocean,
    } = signature
    {
        fields.extend([
            field("fluid.uniform_fluid_id", &fluid_id),
            field("fluid.surface_local_y", &surface_local_y),
            field("fluid.body_id", &body_id),
            field("fluid.is_open_ocean", &is_open_ocean),
        ]);
    }
    if let Some(page) = page {
        fields.extend([
            (
                Cow::Borrowed("fluid.id"),
                chunk_array(ElementKind::U8, 1, page.fluid_id.as_slice()),
            ),
            (
                Cow::Borrowed("fluid.mass"),
                chunk_array(
                    ElementKind::U16,
                    1,
                    bytemuck::cast_slice(page.mass.as_slice()),
                ),
            ),
            (
                Cow::Borrowed("fluid.flow"),
                chunk_array(
                    ElementKind::I8,
                    2,
                    bytemuck::cast_slice(page.flow_xz.as_slice()),
                ),
            ),
            (
                Cow::Borrowed("fluid.active_bricks"),
                linear_array(
                    ElementKind::Hex32,
                    1,
                    bytemuck::cast_slice(&page.active_bricks),
                ),
            ),
        ]);
    }
    fields
}

#[cfg(test)]
mod tests {
    use vox_journal::{JournalArray, JournalValue};

    use super::*;
    use crate::debug::journal::test_support::{Recording, state};
    use crate::voxel_fluid::{FLUID_MASS_UNIT, fluid_local_index};

    fn mass_of(value: &JournalValue) -> Vec<u16> {
        let JournalValue::Array(JournalArray { bytes, .. }) = value else {
            panic!("esperado array");
        };
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect()
    }

    #[test]
    fn flowing_water_is_rebuilt_and_dehydration_keeps_the_storage() {
        let coordinate = [0, 0, 0];
        let mut fluid = FluidManager::new(8, 4096);
        fluid.add_mass([16, 10, 16], 1, i32::from(FLUID_MASS_UNIT));
        let recording = Recording::start("fluid");
        let mut capture = FluidCapture::default();
        capture.capture(&recording.writer, 1, &fluid);
        let is_solid = |world: [i32; 3]| {
            world[1] < 8 || !(0..32).contains(&world[0]) || !(0..32).contains(&world[2])
        };
        for _ in 0..8 {
            fluid.step_simulation(is_solid);
        }
        capture.capture(&recording.writer, 2, &fluid);
        let Some(FluidChunkStorage::Dense(page_index)) = fluid.chunks.get(&coordinate).copied()
        else {
            panic!("pagina densa esperada");
        };
        let expected: Vec<u16> = fluid.pages[page_index].mass.to_vec();
        fluid.dehydrate_chunk(coordinate);
        capture.capture(&recording.writer, 3, &fluid);

        let reader = recording.reader();
        let subject = chunk_subject(coordinate);
        let first = state(&reader, &subject, 1).expect("chunk no tick 1");
        let source = fluid_local_index(16, 10, 16);
        assert_eq!(mass_of(&first["fluid.mass"])[source], FLUID_MASS_UNIT);
        let second = state(&reader, &subject, 2).expect("chunk no tick 2");
        assert_eq!(mass_of(&second["fluid.mass"]), expected);
        assert!(mass_of(&second["fluid.mass"])[source] < FLUID_MASS_UNIT);
        let third = state(&reader, &subject, 3).expect("chunk no tick 3");
        assert_eq!(
            third["fluid.storage"],
            JournalValue::Text("Dormant".to_owned())
        );
        assert!(!third.contains_key("fluid.mass"));
    }
}
