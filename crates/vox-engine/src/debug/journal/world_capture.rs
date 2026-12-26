use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use parking_lot::{Mutex, RwLock};
use vox_journal::{
    ElementKind, JournalChange, JournalFields, JournalSource, JournalValue, JournalWriter,
    SubjectId,
};

use crate::voxel_engine::{ChunkRecord, ChunkState, VoxelEngineShared, WorkerState};
use crate::voxel_mirror::{
    MirrorChunkPage, MirrorManager, MirrorPageState, VoxelEditRequest, mirror_chunk_and_local,
};
use crate::voxel_multiblock::{MultiblockHeader, MultiblockRegistry};
use crate::voxel_types::{ChunkCoordinate, SLOT_INDEX_INVALID};

use super::ecs_capture::{cause_name, chunk_subject, structure_subject};
use super::fields::{chunk_array, field, linear_array, text_fields};

const RECORD_PREFIX: &str = "record.";
const MIRROR_PREFIX: &str = "mirror.";

#[derive(Default)]
pub(crate) struct WorldCapture {
    last_tick: Option<u64>,
    chunks: ChunkMemory,
    structures: StructureMemory,
}

#[derive(Default)]
struct ChunkMemory {
    records: HashMap<ChunkCoordinate, RecordSignature>,
    pages: HashMap<ChunkCoordinate, PageSignature>,
}

#[derive(Default)]
struct StructureMemory {
    instances: HashMap<u32, StructureSignature>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RecordSignature {
    state: ChunkState,
    storage_slot_index: u32,
    generation: u32,
    neighbors: [u32; 6],
    visible: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PageSignature {
    acquisition_count: u64,
    state: MirrorPageState,
    edit_seq: u32,
    pending_fingerprint: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct StructureSignature {
    generation: u32,
    fingerprint: u64,
}

struct ChunkView<'a, Visibility> {
    active_chunks: &'a HashMap<ChunkCoordinate, ChunkRecord>,
    slot_neighbors: &'a [[u32; 6]],
    visible_chunks: &'a HashMap<ChunkCoordinate, Visibility>,
}

type Changes = Vec<(SubjectId, JournalChange)>;

impl WorldCapture {
    pub(crate) fn capture_new_tick(&mut self, shared: &VoxelEngineShared, state: &WorkerState) {
        let Some(session) = super::active() else {
            return;
        };
        let tick = session.current_tick();
        if self.last_tick == Some(tick) {
            return;
        }
        self.capture(&session.writer, tick, shared, state);
    }

    pub(crate) fn capture_final(&mut self, shared: &VoxelEngineShared, state: &WorkerState) {
        let Some(session) = super::active() else {
            return;
        };
        self.capture(&session.writer, session.current_tick(), shared, state);
    }

    fn capture(
        &mut self,
        writer: &JournalWriter,
        tick: u64,
        shared: &VoxelEngineShared,
        state: &WorkerState,
    ) {
        self.last_tick = Some(tick);
        let view: ChunkView<usize> = ChunkView {
            active_chunks: &state.active_chunks,
            slot_neighbors: &state.slot_neighbors,
            visible_chunks: &state.visible_membership,
        };
        capture_chunks(writer, tick, &mut self.chunks, view, &shared.mirror);
        capture_structures(writer, tick, &mut self.structures, &shared.multiblock);
    }
}

pub(crate) fn record_edit_request(world_voxel: [i32; 3], block_id: u32, cause: u8) {
    let Some(session) = super::active() else {
        return;
    };
    write_edit_event(
        &session.writer,
        session.current_tick(),
        JournalSource::Main,
        "edit_requested",
        VoxelEditRequest {
            world_voxel,
            block_id,
            cause,
        },
    );
}

pub(crate) fn record_rejected_edits(rejected: &[(ChunkCoordinate, VoxelEditRequest)]) {
    let Some(session) = super::active() else {
        return;
    };
    for &(_, request) in rejected {
        write_edit_event(
            &session.writer,
            session.current_tick(),
            JournalSource::VoxelWorker,
            "edit_rejected",
            request,
        );
    }
}

fn write_edit_event(
    writer: &JournalWriter,
    tick: u64,
    source: JournalSource,
    name: &'static str,
    request: VoxelEditRequest,
) {
    let _zone = vox_tracy::zone_span("journal_events");
    let mut fields = vec![
        field("world_voxel", &request.world_voxel),
        field("block_id", &request.block_id),
    ];
    fields.extend(text_fields([(
        "cause".to_owned(),
        cause_name(request.cause).to_owned(),
    )]));
    writer.submit(
        chunk_subject(mirror_chunk_and_local(request.world_voxel).0),
        source,
        tick,
        JournalChange::Event {
            name: Cow::Borrowed(name),
            fields,
        },
    );
}

fn submit_changes(writer: &JournalWriter, tick: u64, changes: Changes) {
    for (subject, change) in changes {
        writer.submit(subject, JournalSource::VoxelWorker, tick, change);
    }
}

fn capture_chunks<Visibility>(
    writer: &JournalWriter,
    tick: u64,
    memory: &mut ChunkMemory,
    view: ChunkView<Visibility>,
    mirror: &RwLock<MirrorManager>,
) {
    let _zone = vox_tracy::zone_span("journal_chunks");
    let mut changes = Changes::new();
    record_changes(memory, &view, &mut changes);
    mirror_changes(memory, &mirror.read(), &mut changes);
    submit_changes(writer, tick, changes);
}

fn record_changes<Visibility>(
    memory: &mut ChunkMemory,
    view: &ChunkView<Visibility>,
    changes: &mut Changes,
) {
    let unloaded: Vec<ChunkCoordinate> = memory
        .records
        .keys()
        .filter(|coordinate| !view.active_chunks.contains_key(*coordinate))
        .copied()
        .collect();
    for coordinate in unloaded {
        memory.records.remove(&coordinate);
        memory.pages.remove(&coordinate);
        let subject = chunk_subject(coordinate);
        for prefix in [RECORD_PREFIX, MIRROR_PREFIX] {
            changes.push((
                subject.clone(),
                JournalChange::ClearFields {
                    prefix: Cow::Borrowed(prefix),
                },
            ));
        }
        changes.push((
            subject,
            JournalChange::Event {
                name: Cow::Borrowed("chunk_unloaded"),
                fields: JournalFields::new(),
            },
        ));
    }

    for (&coordinate, record) in view.active_chunks {
        let signature = RecordSignature {
            state: record.state,
            storage_slot_index: record.storage_slot_index,
            generation: record.generation,
            neighbors: view
                .slot_neighbors
                .get(record.storage_slot_index as usize)
                .copied()
                .unwrap_or([SLOT_INDEX_INVALID; 6]),
            visible: view.visible_chunks.contains_key(&coordinate),
        };
        if memory.records.insert(coordinate, signature) == Some(signature) {
            continue;
        }
        let mut fields = text_fields([("record.state".to_owned(), format!("{:?}", record.state))]);
        fields.extend([
            field("record.slot", &signature.storage_slot_index),
            field("record.generation", &signature.generation),
            field("record.visible", &signature.visible),
            (
                Cow::Borrowed("record.neighbors"),
                linear_array(
                    ElementKind::U32,
                    1,
                    bytemuck::cast_slice(&signature.neighbors),
                ),
            ),
        ]);
        changes.push((chunk_subject(coordinate), JournalChange::Update(fields)));
    }
}

fn mirror_changes(memory: &mut ChunkMemory, mirror: &MirrorManager, changes: &mut Changes) {
    memory.pages.retain(|coordinate, _| {
        let present = mirror.pages.contains_key(coordinate);
        if !present {
            changes.push((
                chunk_subject(*coordinate),
                JournalChange::ClearFields {
                    prefix: Cow::Borrowed(MIRROR_PREFIX),
                },
            ));
        }
        present
    });

    for (&coordinate, &page_index) in &mirror.pages {
        let page = &mirror.pool[page_index];
        let signature = PageSignature {
            acquisition_count: page.acquisition_count,
            state: page.state,
            edit_seq: page.edit_seq,
            pending_fingerprint: pending_fingerprint(&page.pending),
        };
        let previous = memory.pages.insert(coordinate, signature);
        if previous == Some(signature) {
            continue;
        }
        let subject = chunk_subject(coordinate);
        if previous.is_some_and(|old| old.acquisition_count != signature.acquisition_count) {
            changes.push((
                subject.clone(),
                JournalChange::ClearFields {
                    prefix: Cow::Borrowed(MIRROR_PREFIX),
                },
            ));
        }
        changes.push((subject, JournalChange::Update(page_fields(page))));
    }
}

fn pending_fingerprint(pending: &[VoxelEditRequest]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for request in pending {
        (request.world_voxel, request.block_id, request.cause).hash(&mut hasher);
    }
    hasher.finish()
}

fn page_fields(page: &MirrorChunkPage) -> JournalFields {
    let pending: Vec<i32> = page
        .pending
        .iter()
        .flat_map(|request| {
            let [x, y, z] = request.world_voxel;
            [x, y, z, request.block_id as i32, i32::from(request.cause)]
        })
        .collect();
    let mut fields = text_fields([("mirror.state".to_owned(), format!("{:?}", page.state))]);
    fields.push(field("mirror.edit_seq", &page.edit_seq));
    fields.push((
        Cow::Borrowed("mirror.pending"),
        linear_array(ElementKind::I32, 5, bytemuck::cast_slice(&pending)),
    ));
    if page.state == MirrorPageState::Materialized {
        fields.push((
            Cow::Borrowed("mirror.blocks"),
            chunk_array(
                ElementKind::BlockId,
                1,
                bytemuck::cast_slice(page.ids.as_slice()),
            ),
        ));
        fields.push((
            Cow::Borrowed("mirror.heights"),
            linear_array(
                ElementKind::U16,
                1,
                bytemuck::cast_slice(page.heights.as_slice()),
            ),
        ));
    }
    fields
}

fn capture_structures(
    writer: &JournalWriter,
    tick: u64,
    memory: &mut StructureMemory,
    registry: &Mutex<MultiblockRegistry>,
) {
    let _zone = vox_tracy::zone_span("journal_structures");
    let changes = structure_changes(memory, &registry.lock().instances);
    submit_changes(writer, tick, changes);
}

fn structure_changes(memory: &mut StructureMemory, instances: &[MultiblockHeader]) -> Changes {
    let mut changes = Changes::new();
    let mut alive = HashSet::new();
    for (index, header) in instances.iter().enumerate() {
        if !header.active {
            continue;
        }
        let index = index as u32;
        alive.insert(index);
        let signature = StructureSignature {
            generation: header.generation,
            fingerprint: structure_fingerprint(header),
        };
        let previous = memory.instances.insert(index, signature);
        if previous == Some(signature) {
            continue;
        }
        if let Some(old) = previous.filter(|old| old.generation != signature.generation) {
            changes.push((
                structure_subject(index, old.generation),
                JournalChange::Removed,
            ));
        }
        changes.push((
            structure_subject(index, header.generation),
            JournalChange::Update(structure_fields(header)),
        ));
    }
    memory.instances.retain(|&index, signature| {
        let present = alive.contains(&index);
        if !present {
            changes.push((
                structure_subject(index, signature.generation),
                JournalChange::Removed,
            ));
        }
        present
    });
    changes
}

fn structure_fingerprint(header: &MultiblockHeader) -> u64 {
    let mut hasher = DefaultHasher::new();
    header.generation.hash(&mut hasher);
    header.definition_index.hash(&mut hasher);
    header.handler_id.hash(&mut hasher);
    header.event_mask.hash(&mut hasher);
    header.flags.hash(&mut hasher);
    header.anchor.hash(&mut hasher);
    header.rotation_yaw.hash(&mut hasher);
    header.instance_seed.hash(&mut hasher);
    header.cell.hash(&mut hasher);
    header.bounds.min_point.hash(&mut hasher);
    header.bounds.max_point.hash(&mut hasher);
    header.voxel_count.hash(&mut hasher);
    header.active_chunk_count.hash(&mut hasher);
    header.state_words.hash(&mut hasher);
    header.occupancy_bits.hash(&mut hasher);
    header.intersecting_chunks.hash(&mut hasher);
    header
        .local_blocks
        .iter()
        .map(|entry| {
            let mut entry_hasher = DefaultHasher::new();
            entry.hash(&mut entry_hasher);
            entry_hasher.finish()
        })
        .fold(0u64, u64::wrapping_add)
        .hash(&mut hasher);
    hasher.finish()
}

fn structure_fields(header: &MultiblockHeader) -> JournalFields {
    let mut local_blocks: Vec<[i32; 4]> = header
        .local_blocks
        .iter()
        .map(|(&[x, y, z], &block_id)| [x, y, z, i32::from(block_id)])
        .collect();
    local_blocks.sort_unstable();
    let mut fields = text_fields([("header.cell".to_owned(), format!("{:?}", header.cell))]);
    fields.extend([
        field("header.generation", &header.generation),
        field("header.active", &header.active),
        field("header.definition_index", &header.definition_index),
        field("header.handler_id", &header.handler_id.0),
        field("header.event_mask", &header.event_mask),
        field("header.flags", &header.flags),
        field("header.anchor", &header.anchor),
        field("header.rotation_yaw", &header.rotation_yaw),
        field("header.instance_seed", &header.instance_seed),
        field("header.bounds_min", &header.bounds.min_point),
        field("header.bounds_max", &header.bounds.max_point),
        field("header.voxel_count", &header.voxel_count),
        field("header.active_chunk_count", &header.active_chunk_count),
        field("header.state_words", &header.state_words),
    ]);
    let arrays: [(&'static str, JournalValue); 3] = [
        (
            "header.occupancy_bits",
            linear_array(
                ElementKind::U64,
                1,
                bytemuck::cast_slice(&header.occupancy_bits),
            ),
        ),
        (
            "header.local_blocks",
            linear_array(ElementKind::I32, 4, bytemuck::cast_slice(&local_blocks)),
        ),
        (
            "header.intersecting_chunks",
            linear_array(
                ElementKind::I32,
                3,
                bytemuck::cast_slice(&header.intersecting_chunks),
            ),
        ),
    ];
    fields.extend(
        arrays
            .into_iter()
            .map(|(name, value)| (Cow::Borrowed(name), value)),
    );
    fields
}

#[cfg(test)]
mod tests {
    use vox_journal::{JournalArray, SubjectKind};

    use super::*;
    use crate::debug::journal::test_support::{Recording, event_names, state};
    use crate::voxel_mirror::mirror_index_from_local;
    use crate::voxel_multiblock::{AabbI32, StructureHandlerId};

    fn block_at(value: &JournalValue, local: [i32; 3]) -> u16 {
        let JournalValue::Array(JournalArray { bytes, .. }) = value else {
            panic!("esperado array");
        };
        let offset = mirror_index_from_local(local) as usize * 2;
        u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
    }

    #[test]
    fn edited_block_and_unloaded_chunk_are_recorded() {
        let coordinate = [0, 0, 0];
        let solid_table = [false, true];
        let mirror = RwLock::new(MirrorManager::new(1, 1));
        {
            let mut guard = mirror.write();
            let page = guard.acquire_page(coordinate).expect("pagina");
            guard.fill_empty(page, &solid_table);
        }
        let mut active_chunks = HashMap::from([(
            coordinate,
            ChunkRecord {
                state: ChunkState::Renderable,
                storage_slot_index: 0,
                generation: 1,
            },
        )]);
        let slot_neighbors = vec![[SLOT_INDEX_INVALID; 6]];
        let visible_chunks = HashMap::from([(coordinate, 0usize)]);
        let recording = Recording::start("chunks");
        let mut memory = ChunkMemory::default();
        let capture =
            |tick: u64,
             memory: &mut ChunkMemory,
             active_chunks: &HashMap<ChunkCoordinate, ChunkRecord>| {
                capture_chunks(
                    &recording.writer,
                    tick,
                    memory,
                    ChunkView {
                        active_chunks,
                        slot_neighbors: &slot_neighbors,
                        visible_chunks: &visible_chunks,
                    },
                    &mirror,
                );
            };

        capture(1, &mut memory, &active_chunks);
        mirror
            .write()
            .journal_apply(coordinate, [1, 2, 3], 1, &solid_table);
        capture(2, &mut memory, &active_chunks);
        active_chunks.clear();
        mirror.write().release_page(coordinate);
        capture(3, &mut memory, &active_chunks);
        {
            let mut guard = mirror.write();
            guard.acquire_page(coordinate).expect("pagina reutilizada");
        }
        capture(4, &mut memory, &active_chunks);

        let reader = recording.reader();
        let subject = chunk_subject(coordinate);
        let first = state(&reader, &subject, 1).expect("chunk no tick 1");
        assert_eq!(block_at(&first["mirror.blocks"], [1, 2, 3]), 0);
        assert_eq!(first["record.visible"], JournalValue::Bool(true));
        let second = state(&reader, &subject, 2).expect("chunk no tick 2");
        assert_eq!(block_at(&second["mirror.blocks"], [1, 2, 3]), 1);
        let third = state(&reader, &subject, 3).expect("chunk no tick 3");
        assert!(third.is_empty());
        let fourth = state(&reader, &subject, 4).expect("chunk no tick 4");
        assert_eq!(
            fourth["mirror.state"],
            JournalValue::Text("PendingReadback".to_owned())
        );
        assert!(!fourth.contains_key("mirror.blocks"));
        assert_eq!(event_names(&reader, &subject), vec!["chunk_unloaded"]);
    }

    #[test]
    fn structure_appears_changes_and_is_removed() {
        let mut header = MultiblockHeader {
            generation: 1,
            active: true,
            definition_index: 0,
            handler_id: StructureHandlerId(0),
            event_mask: 0,
            flags: 0,
            anchor: [1, 2, 3],
            rotation_yaw: 0,
            instance_seed: 9,
            cell: None,
            bounds: AabbI32 {
                min_point: [0, 0, 0],
                max_point: [1, 1, 1],
            },
            voxel_count: 1,
            active_chunk_count: 1,
            state_words: [0; 4],
            occupancy_bits: vec![1],
            local_blocks: HashMap::from([([0, 0, 0], 1)]),
            intersecting_chunks: vec![[0, 0, 0]],
        };
        let recording = Recording::start("structures");
        let mut memory = StructureMemory::default();
        let mut capture = |tick: u64, header: &MultiblockHeader| {
            let changes = structure_changes(&mut memory, std::slice::from_ref(header));
            let count = changes.len();
            submit_changes(&recording.writer, tick, changes);
            count
        };

        assert_eq!(capture(1, &header), 1);
        assert_eq!(capture(2, &header), 0);
        header.local_blocks.insert([0, 0, 0], 2);
        assert_eq!(capture(3, &header), 1);
        header.active = false;
        assert_eq!(capture(4, &header), 1);

        let reader = recording.reader();
        let subject = structure_subject(0, 1);
        assert_eq!(subject.kind, SubjectKind::Structure);
        let third = state(&reader, &subject, 3).expect("estrutura no tick 3");
        assert!(matches!(
            &third["header.local_blocks"],
            JournalValue::Array(array) if array.bytes[12..16] == 2i32.to_le_bytes()
        ));
        assert_eq!(state(&reader, &subject, 4), None);
    }

    #[test]
    fn edit_request_is_an_event_on_the_chunk() {
        let recording = Recording::start("edit_request");
        write_edit_event(
            &recording.writer,
            1,
            JournalSource::Main,
            "edit_requested",
            VoxelEditRequest {
                world_voxel: [-1, 0, 40],
                block_id: 0,
                cause: vox_mod_abi::EDIT_CAUSE_PLAYER,
            },
        );
        let reader = recording.reader();
        assert_eq!(
            event_names(&reader, &chunk_subject([-1, 0, 1])),
            vec!["edit_requested"]
        );
    }
}
