use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use glam::Vec3;
use parking_lot::Mutex;
use vox_save::{
    PlayerState, RegionData, SaveDirectory, SavedComponent, SavedMob, SavedMod, SavedVoxelEdit,
    SavedVoxelEntity, SimulationState, UnknownSection, WorldManifest,
};
use vox_vpack::BiomeGlobals;

use super::capture::{collect_voxel_capture, overlay_edits};
use super::content::{encode_voxel_edits, merge_mods};
use super::ecs_state::{EcsCapture, EcsRecords, capture_ecs_state};
use super::region_content::WorldContent;
use super::residency::RegionOwners;
use super::*;
use crate::block_behaviors::FuelBurner;
use crate::chunk_ticker::ChunkTickerRegistry;
use crate::config::Config;
use crate::job_system::JobSystem;
use crate::mob::{
    DormantEntityStore, DormantMobRecord, MobChunkIndex, MobSpeciesId, MobVitals, spawn_mob_entity,
};
use crate::stateful_voxel::{
    DormantDynamicComponent, DormantVoxelStore, DynamicVoxelLight, LastSimulatedTick,
    StructureInstance, VoxelBlockId, VoxelChunk, VoxelPosition, capture_structure_records,
    capture_voxel_records, dehydrate_structure_entity, hydrate_chunk, restore_structure_records,
    spawn_or_hydrate_structure_entity,
};
use crate::tick_schedule::SimulationClock;
use crate::voxel_edit::{EditChunkTarget, EditManager, UnconfirmedEdit, voxel_chunk_and_index};
use crate::voxel_engine::{GenerationTask, StructureInstanceRef, WorldLifecycleEvent};
use crate::voxel_fluid::FluidManager;
use crate::voxel_fluid_worker::{FluidBridge, spawn_fluid_worker};
use crate::voxel_mirror::MirrorManager;
use crate::voxel_multiblock::{
    MultiblockAssetsView, MultiblockRegistry, STRUCTURE_HANDLER_INVALID, SpawnedStructure,
};
use crate::voxel_types::ChunkCoordinate;
use crate::voxel_types::{
    BiomeDefinition, CHUNK_VOXEL_COUNT, EditChunkJob, MAX_EDIT_JOBS_PER_FLUSH, MAX_EDITS_PER_FLUSH,
    StampChunkJob,
};
use crate::wasm_ecs_runtime::{AlignedRawBytes, ComponentRegistry, WasmFrameContext};
use crate::world_edits::{ChunkEdits, WorldEditStore};
use crate::world_regions::{RegionCoordinate, RegionGate};

struct TemporaryWorld {
    path: PathBuf,
}

struct OpenedSession {
    edits: OpenedEdits,
    records: EcsRecords,
    restored: RestoredState,
    controller: WorldSaveController,
}

#[derive(Default)]
struct OpenedEdits {
    store: WorldEditStore,
    fluids: FluidCapture,
    spawned_structures: Vec<SpawnedStructure>,
}

struct CaptureOnly<Capture>(Capture);

trait DriveWithCapture {
    fn update_with(
        &mut self,
        now: Instant,
        autosave_minutes: u32,
        capture: impl FnMut() -> Option<SaveParts>,
    );
    fn save_on_exit_with(
        &mut self,
        now: Instant,
        capture: impl FnMut() -> Option<SaveParts>,
    ) -> Result<(), String>;
}

struct FakeCapture {
    ecs: EcsCapture,
    pending: Vec<Sender<VoxelCapture>>,
    taken: usize,
}

impl DriveWithCapture for WorldSaveController {
    fn update_with(
        &mut self,
        now: Instant,
        autosave_minutes: u32,
        capture: impl FnMut() -> Option<SaveParts>,
    ) {
        self.update_with_owners(now, autosave_minutes, &mut CaptureOnly(capture));
    }

    fn save_on_exit_with(
        &mut self,
        now: Instant,
        capture: impl FnMut() -> Option<SaveParts>,
    ) -> Result<(), String> {
        self.save_on_exit_with_owners(now, &mut CaptureOnly(capture))
    }
}

impl<Capture: FnMut() -> Option<SaveParts>> RegionOwners for CaptureOnly<Capture> {
    fn camera_chunk(&self) -> ChunkCoordinate {
        [0, 0, 0]
    }

    fn load_radius(&self) -> i32 {
        0
    }

    fn restore_region(&mut self, _: RegionCoordinate, _: WorldContent) {}

    fn close_region(&mut self, _: RegionCoordinate) {}

    fn reopen_region(&mut self, _: RegionCoordinate) {}

    fn take_quiet_regions(&mut self) -> Vec<RegionCoordinate> {
        Vec::new()
    }

    fn extract_region(&mut self, _: RegionCoordinate) -> SaveParts {
        unreachable!()
    }

    fn active_mob_regions(&mut self) -> HashSet<RegionCoordinate> {
        HashSet::new()
    }

    fn capture(&mut self) -> Option<SaveParts> {
        self.0()
    }
}

impl TemporaryWorld {
    fn create() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "vox-world-save-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        SaveDirectory::create(&path, &WorldManifest::new("teste", 4321, 0)).unwrap();
        Self { path }
    }

    fn commit(&self, manifest: WorldManifest, regions: &BTreeMap<[i32; 3], RegionData>) {
        let changes = regions
            .iter()
            .map(|(&region, data)| (region, Some(data.encode().unwrap())))
            .collect();
        let mut opened = SaveDirectory::open(&self.path).unwrap();
        opened.session.commit(manifest, &changes).unwrap();
    }

    fn session(&self, names: &ContentNames) -> WorldSession {
        LoadedWorld::open(&self.path)
            .unwrap()
            .into_session_with(names.clone())
            .unwrap()
    }

    fn open(&self, names: &ContentNames) -> OpenedSession {
        let mut session = self.session(names);
        let mut loaded = WorldContent {
            fluids: Some(FluidCapture::new()),
            ..WorldContent::default()
        };
        for content in session.controller.residency.load_all() {
            loaded.fill_from(content);
        }
        let mut edits = OpenedEdits {
            fluids: loaded.fluids.unwrap_or_default(),
            spawned_structures: loaded.voxel.spawned_structures,
            ..OpenedEdits::default()
        };
        edits.store.restore(loaded.voxel.chunks);
        OpenedSession {
            edits,
            records: loaded.records,
            restored: session.restored,
            controller: session.controller,
        }
    }

    fn region(&self, region: RegionCoordinate) -> RegionData {
        let opened = SaveDirectory::open(&self.path).unwrap();
        SaveDirectory::read_region(&self.path, &opened.session.regions()[&region]).unwrap()
    }
}

impl Drop for TemporaryWorld {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

impl FakeCapture {
    fn parts(&mut self) -> Option<SaveParts> {
        let (sender, receiver) = mpsc::channel();
        self.pending.push(sender);
        self.taken += 1;
        Some(SaveParts {
            ecs: self.ecs.clone(),
            voxel: receiver,
            fluid: None,
        })
    }
}

fn names(blocks: &[&str]) -> ContentNames {
    ContentNames {
        blocks: blocks.iter().map(|name| (*name).to_owned()).collect(),
        ..ContentNames::default()
    }
}

fn full_names() -> ContentNames {
    names(&["core:air", "core:stone", "mod:lamp"])
}

fn chunk_edits(voxels: &[(u16, u16)]) -> Arc<ChunkEdits> {
    let mut edits = ChunkEdits::default();
    for &(voxel_index, block_id) in voxels {
        edits.set(voxel_index, block_id);
    }
    Arc::new(edits)
}

fn voxels_of(session: &OpenedSession, chunk: [i32; 3]) -> Vec<(u16, u16, bool)> {
    let edits = session.edits.store.chunk(chunk).unwrap();
    let mut voxels: Vec<(u16, u16, bool)> = edits
        .iter()
        .map(|(voxel_index, block_id)| (voxel_index, block_id, edits.orphan(voxel_index).is_some()))
        .collect();
    voxels.sort_unstable();
    voxels
}

fn drive_until_idle(
    controller: &mut WorldSaveController,
    now: Instant,
    capture: &mut FakeCapture,
    chunks: &HashMap<[i32; 3], Arc<ChunkEdits>>,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.scheduler.in_flight() {
        assert!(Instant::now() < deadline, "gravacao nao terminou");
        for sender in capture.pending.drain(..) {
            let _ = sender.send(VoxelCapture {
                chunks: chunks.clone(),
                ..VoxelCapture::default()
            });
        }
        thread::sleep(Duration::from_millis(2));
        controller.update_with(now, 0, || capture.parts());
    }
}

fn save_once(
    session: &mut OpenedSession,
    ecs: EcsCapture,
    chunks: &HashMap<[i32; 3], Arc<ChunkEdits>>,
) {
    let now = Instant::now();
    let mut capture = FakeCapture {
        ecs,
        pending: Vec::new(),
        taken: 0,
    };
    session.controller.update_with(now, 0, || capture.parts());
    session.controller.request_save();
    session.controller.update_with(now, 0, || capture.parts());
    drive_until_idle(&mut session.controller, now, &mut capture, chunks);
    assert_eq!(session.controller.status(), WorldSaveStatus::Saved);
}

fn save_capture(
    session: &mut OpenedSession,
    ecs: EcsCapture,
    voxel: &VoxelCapture,
    fluid: Option<FluidCapture>,
) {
    let now = Instant::now();
    let mut capture = || {
        let (voxel_sender, voxel_receiver) = mpsc::channel();
        voxel_sender.send(voxel.clone()).unwrap();
        let fluid_receiver = fluid.clone().map(|fluid| {
            let (fluid_sender, fluid_receiver) = mpsc::channel();
            fluid_sender.send(fluid).unwrap();
            fluid_receiver
        });
        Some(SaveParts {
            ecs: ecs.clone(),
            voxel: voxel_receiver,
            fluid: fluid_receiver,
        })
    };
    session.controller.update_with(now, 0, || None);
    session
        .controller
        .save_on_exit_with(now, &mut capture)
        .unwrap();
}

fn pairs(edits: &[UnconfirmedEdit]) -> Vec<(u16, u16)> {
    edits
        .iter()
        .map(|edit| (edit.voxel_index, edit.block_id))
        .collect()
}

#[test]
fn save_load_applies_the_world_seed() {
    let world = TemporaryWorld::create();
    let loaded = LoadedWorld::open(&world.path).unwrap();
    let mut globals = BiomeGlobals {
        semente: 1,
        ..BiomeGlobals::default()
    };
    loaded.apply_seed(&mut globals);
    assert_eq!(globals.semente, 4321);
}

#[test]
fn save_load_recovers_from_a_block_outside_the_palette() {
    let world = TemporaryWorld::create();
    let mut region = RegionData::default();
    region.voxel_edits.insert(
        [0, 0, 0],
        vec![SavedVoxelEdit {
            voxel_index: 1,
            block: 9,
        }],
    );
    world.commit(
        WorldManifest::new("teste", 4321, 0),
        &BTreeMap::from([([0, 0, 0], region)]),
    );
    let session = world.session(&full_names());
    assert_eq!(session.controller.status(), WorldSaveStatus::Recovered);
    assert!(
        session
            .controller
            .residency
            .catalog()
            .stored_regions()
            .is_empty()
    );
}

#[test]
fn save_load_keeps_missing_blocks_until_the_position_is_changed() {
    let world = TemporaryWorld::create();
    let chunk = [-1, 0, 17];
    let mut session = world.open(&full_names());
    let chunks = HashMap::from([(chunk, chunk_edits(&[(1, 2), (2, 2), (3, 0), (4, 1)]))]);
    save_once(&mut session, EcsCapture::default(), &chunks);
    drop(session);

    let without_mod = names(&["core:air", "core:stone"]);
    let mut session = world.open(&without_mod);
    assert_eq!(
        voxels_of(&session, chunk),
        vec![(1, 0, true), (2, 0, true), (3, 0, false), (4, 1, false)]
    );
    let mut chunks = session.edits.store.snapshot();
    overlay_edits(
        &mut chunks,
        [
            UnconfirmedEdit {
                coordinate: chunk,
                voxel_index: 1,
                block_id: 0,
                cause: vox_mod_abi::EDIT_CAUSE_UNKNOWN,
            },
            UnconfirmedEdit {
                coordinate: chunk,
                voxel_index: 2,
                block_id: 1,
                cause: vox_mod_abi::EDIT_CAUSE_UNKNOWN,
            },
        ],
    );
    save_once(&mut session, EcsCapture::default(), &chunks);
    drop(session);

    let session = world.open(&full_names());
    assert_eq!(
        voxels_of(&session, chunk),
        vec![(1, 2, false), (2, 1, false), (3, 0, false), (4, 1, false)]
    );
}

#[test]
fn save_load_confirmed_air_over_a_missing_block_forgets_it() {
    let mut edits = ChunkEdits::default();
    edits.set_orphan(5, 3);
    let mut store = WorldEditStore::from_chunks(HashMap::from([([0, 0, 0], edits)]));
    store.record([0, 0, 0], 5, 1);
    store.record([0, 0, 0], 5, 0);
    assert_eq!(store.chunk([0, 0, 0]).unwrap().orphan(5), None);
    assert_eq!(store.voxel_count(), 1);
}

#[test]
fn save_load_preserves_sections_that_are_not_captured() {
    let world = TemporaryWorld::create();
    let mut manifest = WorldManifest::new("teste", 4321, 0);
    manifest.palettes.blocks.index_of_or_insert("gone:block");
    manifest.palettes.mobs.index_of_or_insert("gone:beast");
    manifest.mods.push(SavedMod {
        id: "core".to_owned(),
        version: "1.0.0".to_owned(),
        payload_crc32: 77,
    });
    let component = SavedComponent {
        name: "gone:data".to_owned(),
        bytes: vec![1, 2, 3],
    };
    let mut region = RegionData::default();
    region.voxel_entities.insert(
        [0, 0, 0],
        vec![SavedVoxelEntity {
            world_voxel: [1, 2, 3],
            block: 0,
            last_simulated_tick: 4,
            light: None,
            components: vec![component],
        }],
    );
    region.mobs.insert(
        [0, 0, 0],
        vec![SavedMob {
            species: 0,
            position: [1.0, 2.0, 3.0],
            yaw_radians: 0.0,
            health: 1.0,
            hunger: 0.0,
            fear: 0.0,
            energy: 1.0,
            ai_phase: 0,
            components: Vec::new(),
        }],
    );
    region.unknown_sections.push(UnknownSection {
        kind: 99,
        bytes: vec![9, 9],
    });
    world.commit(manifest, &BTreeMap::from([([0, 0, 0], region.clone())]));

    let mut session = world.open(&ContentNames {
        mods: vec![("core".to_owned(), "1.0.0".to_owned())],
        ..full_names()
    });
    let chunks = HashMap::from([([0, 0, 0], chunk_edits(&[(1, 1)]))]);
    save_once(&mut session, EcsCapture::default(), &chunks);
    drop(session);

    let saved = world.region([0, 0, 0]);
    let opened = SaveDirectory::open(&world.path).unwrap();
    assert_eq!(saved.voxel_entities, region.voxel_entities);
    assert_eq!(saved.mobs, region.mobs);
    assert_eq!(saved.unknown_sections, region.unknown_sections);
    assert_eq!(saved.voxel_edits[&[0, 0, 0]].len(), 1);
    assert_eq!(
        opened.manifest.palettes.blocks.names(),
        ["gone:block", "core:stone"]
    );
    assert_eq!(opened.manifest.palettes.mobs.names(), ["gone:beast"]);
    assert_eq!(opened.manifest.mods[0].payload_crc32, 77);
}

#[test]
fn save_load_keeps_mod_checksum_only_for_the_same_version() {
    let previous = [SavedMod {
        id: "core".to_owned(),
        version: "1.0.0".to_owned(),
        payload_crc32: 5,
    }];
    let merged = merge_mods(
        &previous,
        &[
            ("core".to_owned(), "2.0.0".to_owned()),
            ("extra".to_owned(), "1.0.0".to_owned()),
        ],
    );
    assert_eq!(merged.len(), 2);
    assert!(merged.iter().all(|saved| saved.payload_crc32 == 0));
}

#[test]
fn save_capture_orders_unconfirmed_edits_from_oldest_to_newest() {
    let mut manager = EditManager::new();
    let mut jobs = vec![EditChunkJob::default(); 2 * MAX_EDIT_JOBS_PER_FLUSH];
    let mut ring = vec![0u32; 2 * MAX_EDITS_PER_FLUSH];
    let ready = |_| EditChunkTarget::Ready {
        storage_slot_index: 3,
        generation: 1,
    };
    for (frame_index, block_id, signal_value) in [(1, 1, 8), (0, 2, 9)] {
        manager.enqueue([1, 0, 0], block_id);
        manager.stage_flush(ready, |_, _, _, _| {});
        manager.write_ring(
            frame_index,
            2,
            signal_value,
            jobs.as_mut_ptr(),
            ring.as_mut_ptr(),
        );
    }
    manager.enqueue([1, 0, 0], 3);
    manager.stage_flush(ready, |_, _, _, _| {});
    manager.enqueue([1, 0, 0], 4);
    manager.stage_flush(|_| EditChunkTarget::Unavailable, |_, _, _, _| {});
    assert_eq!(
        pairs(&manager.unconfirmed_edits()),
        [(1, 1), (1, 2), (1, 4)]
    );

    let mut manager = EditManager::new();
    manager.enqueue([1, 0, 0], 3);
    manager.stage_flush(ready, |_, _, _, _| {});
    manager.defer_to_pending(
        [0, 0, 0],
        crate::voxel_mirror::VoxelEditRequest {
            world_voxel: [1, 0, 0],
            block_id: 4,
            cause: 0,
        },
    );
    manager.enqueue([1, 0, 0], 5);
    let unconfirmed = manager.unconfirmed_edits();
    assert_eq!(pairs(&unconfirmed), [(1, 3), (1, 4), (1, 5)]);
    let mut chunks = HashMap::from([([0, 0, 0], chunk_edits(&[(1, 9), (2, 9)]))]);
    let confirmed = Arc::clone(&chunks[&[0, 0, 0]]);
    overlay_edits(&mut chunks, unconfirmed);
    let mut voxels: Vec<(u16, u16)> = chunks[&[0, 0, 0]].iter().collect();
    voxels.sort_unstable();
    assert_eq!(voxels, [(1, 5), (2, 9)]);
    assert_eq!(confirmed.iter().filter(|&(_, block)| block == 9).count(), 2);
}

#[test]
fn save_capture_drops_ring_edits_after_feedback() {
    let mut manager = EditManager::new();
    let mut jobs = vec![EditChunkJob::default(); 2 * MAX_EDIT_JOBS_PER_FLUSH];
    let mut ring = vec![0u32; 2 * MAX_EDITS_PER_FLUSH];
    let results = vec![0u32; 2 * MAX_EDITS_PER_FLUSH];
    manager.enqueue([1, 0, 0], 1);
    manager.stage_flush(
        |_| EditChunkTarget::Ready {
            storage_slot_index: 3,
            generation: 1,
        },
        |_, _, _, _| {},
    );
    manager.write_ring(0, 2, 8, jobs.as_mut_ptr(), ring.as_mut_ptr());
    manager.collect_feedback(
        2,
        8,
        results.as_ptr(),
        jobs.as_ptr(),
        ring.as_ptr(),
        |_, _| {},
        |_, _| {},
        |_| {},
    );
    assert!(manager.unconfirmed_edits().is_empty());
}

#[test]
fn save_capture_coalesces_requests_made_during_a_write() {
    let world = TemporaryWorld::create();
    let mut session = world.open(&full_names());
    let controller = &mut session.controller;
    let now = Instant::now();
    let mut capture = FakeCapture {
        ecs: EcsCapture::default(),
        pending: Vec::new(),
        taken: 0,
    };
    controller.update_with(now, 0, || capture.parts());
    for _ in 0..3 {
        controller.request_save();
        controller.update_with(now, 0, || capture.parts());
    }
    assert_eq!(capture.taken, 1);
    assert_eq!(controller.status(), WorldSaveStatus::Saving);
    drive_until_idle(controller, now, &mut capture, &HashMap::new());
    assert_eq!(capture.taken, 2);
    assert_eq!(controller.status(), WorldSaveStatus::Saved);
}

#[test]
fn save_capture_saves_automatically_after_the_interval_from_the_first_frame() {
    let world = TemporaryWorld::create();
    let mut session = world.open(&full_names());
    let controller = &mut session.controller;
    let first_frame = Instant::now() + Duration::from_secs(3600);
    let mut capture = FakeCapture {
        ecs: EcsCapture::default(),
        pending: Vec::new(),
        taken: 0,
    };
    controller.update_with(first_frame, 5, || capture.parts());
    controller.update_with(first_frame + Duration::from_secs(299), 5, || {
        capture.parts()
    });
    controller.update_with(first_frame + Duration::from_secs(900), 0, || {
        capture.parts()
    });
    assert_eq!(capture.taken, 0);
    let due = first_frame + Duration::from_secs(300);
    controller.update_with(due, 5, || capture.parts());
    assert_eq!(capture.taken, 1);
    drive_until_idle(controller, due, &mut capture, &HashMap::new());
    drop(session);
    let manifest = SaveDirectory::read_manifest(&world.path).unwrap();
    assert_eq!(manifest.played_seconds, 300);
    assert!(manifest.last_saved_at.is_some());
}

#[test]
fn save_capture_that_fails_writes_nothing() {
    let world = TemporaryWorld::create();
    let before = fs::read(world.path.join("world.json")).unwrap();
    let mut session = world.open(&full_names());
    let now = Instant::now();
    session.controller.update_with(now, 0, || None);
    let result = session.controller.save_on_exit_with(now, || {
        let (_, voxel) = mpsc::channel();
        Some(SaveParts {
            ecs: EcsCapture::default(),
            voxel,
            fluid: None,
        })
    });
    assert!(result.is_err());
    assert!(matches!(
        session.controller.status(),
        WorldSaveStatus::Failed(_)
    ));
    drop(session);
    assert_eq!(fs::read(world.path.join("world.json")).unwrap(), before);
    assert!(region_files(&world.path).is_empty());
}

#[test]
fn save_capture_reports_a_failed_exit_capture_after_an_earlier_success() {
    let world = TemporaryWorld::create();
    let mut session = world.open(&full_names());
    let now = Instant::now();
    session.controller.update_with(now, 0, || None);
    session.controller.request_save();
    session.controller.update_with(now, 0, || {
        let (sender, voxel) = mpsc::channel();
        sender.send(VoxelCapture::default()).unwrap();
        Some(SaveParts {
            ecs: EcsCapture::default(),
            voxel,
            fluid: None,
        })
    });
    assert!(session.controller.save_on_exit_with(now, || None).is_err());
}

#[test]
fn save_capture_on_exit_before_the_first_frame_does_nothing() {
    let world = TemporaryWorld::create();
    let mut session = world.open(&full_names());
    let result = session
        .controller
        .save_on_exit_with(Instant::now(), || panic!("nao deve capturar"));
    assert!(result.is_ok());
}

#[test]
fn save_capture_write_errors_are_reported_and_keep_the_save() {
    let world = TemporaryWorld::create();
    let mut session = world.open(&full_names());
    fs::remove_dir_all(world.path.join("regions")).unwrap();
    fs::write(world.path.join("regions"), b"bloqueio").unwrap();
    let now = Instant::now();
    session.controller.update_with(now, 0, || None);
    let result = session.controller.save_on_exit_with(now, || {
        let (sender, voxel) = mpsc::channel();
        sender.send(VoxelCapture::default()).unwrap();
        Some(SaveParts {
            ecs: EcsCapture::default(),
            voxel,
            fluid: None,
        })
    });
    assert!(result.is_err());
}

#[test]
fn save_capture_encodes_blocks_by_name() {
    let mut palette = vox_save::NamePalette::default();
    palette.index_of_or_insert("mod:lamp");
    let chunks = HashMap::from([([16, 0, -1], chunk_edits(&[(0, 2), (1, 0), (2, 40)]))]);
    let regions = encode_voxel_edits(&chunks, &mut palette, &full_names().blocks);
    assert_eq!(palette.names(), ["mod:lamp", "core:air"]);
    assert_eq!(
        regions[&[1, 0, -1]][&[16, 0, -1]],
        [
            SavedVoxelEdit {
                voxel_index: 0,
                block: 0
            },
            SavedVoxelEdit {
                voxel_index: 1,
                block: 1
            },
        ]
    );
}

#[test]
fn save_player_and_clock_round_trip() {
    let world = TemporaryWorld::create();
    let block_names = full_names().blocks;
    let config = Config::default();
    let mut ecs = EcsWorld::new();
    ecs.spawn_player(Vec3::new(0.5, 80.0, 0.5), 640, 360, &config);
    ecs.restore_player_pose(Vec3::new(10.5, -3.25, 7.0), Vec3::new(12.0, 45.0, 0.0));
    ecs.set_selected_block(2);
    ecs.world.resource_mut::<SimulationClock>().tick = 900;
    ecs.world
        .resource_mut::<crate::world_clock::WorldClock>()
        .set_time_ticks(900, 3 * 72_000 + 66_000);
    ecs.world.resource_mut::<WasmFrameContext>().elapsed_seconds = 15.5;
    ecs.world
        .resource_mut::<crate::mob::MobSpawnerState>()
        .next_phase = 4;
    {
        let mut tickers = ecs.world.resource_mut::<ChunkTickerRegistry>();
        tickers.record_chunk_loaded([0, 0, 0], 10);
        tickers.record_chunk_loaded([5, 0, 0], 10);
        tickers.record_chunk_unloaded([5, 0, 0], 20);
    }
    let captured = capture_ecs_state(&mut ecs, &block_names).unwrap();
    assert_eq!(
        captured.records.chunk_ticks,
        BTreeMap::from([([0, 0, 0], 900), ([5, 0, 0], 20)])
    );
    let mut session = world.open(&full_names());
    save_once(&mut session, captured, &HashMap::new());
    drop(session);

    let session = world.open(&full_names());
    let mut restored = EcsWorld::new();
    restored.spawn_player(Vec3::new(0.5, 80.0, 0.5), 640, 360, &config);
    restore_ecs_state(&mut restored, &session.restored, &block_names);
    restore_region_records(&mut restored.world, session.records.clone());
    let pose = restored.render_pose();
    assert!(
        pose.position
            .abs_diff_eq(Vec3::new(10.5, -3.25, 7.0), 1.0e-4)
    );
    assert_eq!(pose.rotation, Vec3::new(12.0, 45.0, 0.0));
    assert_eq!(restored.selected_block(), 2);
    assert_eq!(restored.world.resource::<SimulationClock>().tick, 900);
    let restored_clock = restored.world.resource::<crate::world_clock::WorldClock>();
    assert_eq!(restored_clock.day_index(900), 3);
    assert!((restored_clock.day_fraction(900) - (22.0 / 24.0)).abs() < 1e-4);
    drop(session);

    let mut legacy_session = world.open(&full_names());
    if let Some(simulation) = legacy_session.restored.simulation.as_mut() {
        simulation.world_time_ticks = None;
        simulation.world_day_length_ticks = None;
    }
    let mut legacy_ecs = EcsWorld::new();
    legacy_ecs.spawn_player(Vec3::new(0.5, 80.0, 0.5), 640, 360, &config);
    restore_ecs_state(&mut legacy_ecs, &legacy_session.restored, &block_names);
    let legacy_clock = legacy_ecs.world.resource::<crate::world_clock::WorldClock>();
    assert_eq!(legacy_clock.day_index(900), 0);
    assert!((legacy_clock.day_fraction(900) - 0.375).abs() < 1e-4);
    assert_eq!(
        restored
            .world
            .resource::<WasmFrameContext>()
            .elapsed_seconds,
        15.5
    );
    assert_eq!(
        restored
            .world
            .resource::<crate::mob::MobSpawnerState>()
            .next_phase,
        4
    );
    assert_eq!(
        restored
            .world
            .resource::<ChunkTickerRegistry>()
            .chunk_ticks_at(900),
        BTreeMap::from([([0, 0, 0], 900), ([5, 0, 0], 20)])
    );
    let entity = restored.player_entity.unwrap();
    let controller = restored
        .world
        .get::<crate::ecs::PlayerController>(entity)
        .unwrap();
    assert!(controller.frozen);
    assert_eq!(controller.body_min, controller.previous_body_min);
}

#[test]
fn save_player_with_invalid_values_uses_the_default_spawn() {
    let config = Config::default();
    let spawn = Vec3::new(0.5, 80.0, 0.5);
    for position in [
        [f32::NAN, 0.0, 0.0],
        [0.0, f32::INFINITY, 0.0],
        [2.0e7, 0.0, 0.0],
    ] {
        let mut ecs = EcsWorld::new();
        ecs.spawn_player(spawn, 640, 360, &config);
        let restored = RestoredState {
            player: Some(PlayerState {
                position,
                ..PlayerState::default()
            }),
            simulation: Some(SimulationState {
                elapsed_seconds: f64::NAN,
                ..SimulationState::default()
            }),
        };
        restore_ecs_state(&mut ecs, &restored, &[]);
        assert_eq!(ecs.render_pose().position, spawn);
        assert_eq!(
            ecs.world.resource::<WasmFrameContext>().elapsed_seconds,
            0.0
        );
    }
}

#[test]
fn save_player_capture_never_stores_non_finite_values() {
    let mut ecs = EcsWorld::new();
    ecs.spawn_player(Vec3::new(f32::NAN, 0.0, 0.0), 640, 360, &Config::default());
    ecs.world.resource_mut::<WasmFrameContext>().elapsed_seconds = f64::INFINITY;
    let captured = capture_ecs_state(&mut ecs, &[]).unwrap();
    assert!(captured.player.is_none());
    assert_eq!(captured.simulation.elapsed_seconds, 0.0);
}

fn region_files(world: &Path) -> Vec<PathBuf> {
    fs::read_dir(world.join("regions"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

const MOD_COMPONENT: &str = "mod:moisture";
const HERBIVORE: &str = "core:herbivore_pilot";
const STRUCTURE_BLOCK: u16 = 1;

fn living_names() -> ContentNames {
    ContentNames {
        mobs: vec![HERBIVORE.to_owned()],
        structures: vec!["core:post".to_owned()],
        fluids: vec!["core:none".to_owned(), "core:water".to_owned()],
        ..full_names()
    }
}

fn ecs_with_components(component_size: usize) -> EcsWorld {
    let mut ecs = EcsWorld::new();
    ecs.spawn_player(Vec3::new(0.5, 80.0, 0.5), 640, 360, &Config::default());
    let mut registry = ecs.world.remove_resource::<ComponentRegistry>().unwrap();
    registry
        .register_or_resolve(&mut ecs.world, MOD_COMPONENT, component_size, 4)
        .unwrap();
    ecs.world.insert_resource(registry);
    ecs
}

fn insert_mod_component(ecs: &mut EcsWorld, entity: bevy_ecs::prelude::Entity, bytes: &[u8]) {
    let registered = ecs
        .world
        .resource::<ComponentRegistry>()
        .get_by_name(MOD_COMPONENT)
        .unwrap()
        .clone();
    let aligned = AlignedRawBytes::new(registered.layout, bytes);
    unsafe {
        ecs.world
            .entity_mut(entity)
            .insert_by_id(registered.component_id, aligned.into_owning_ptr());
    }
}

fn spawn_voxel(ecs: &mut EcsWorld, world_voxel: [i32; 3]) -> bevy_ecs::prelude::Entity {
    ecs.world
        .spawn((
            VoxelPosition(world_voxel),
            VoxelChunk(voxel_chunk_and_index(world_voxel).0),
            VoxelBlockId(2),
            LastSimulatedTick(42),
        ))
        .id()
}

fn restored_ecs(session: &OpenedSession, component_size: usize) -> EcsWorld {
    let mut ecs = ecs_with_components(component_size);
    restore_ecs_state(&mut ecs, &session.restored, &living_names().blocks);
    restore_region_records(&mut ecs.world, session.records.clone());
    ecs
}

fn component(bytes: &[u8]) -> DormantDynamicComponent {
    DormantDynamicComponent {
        component_name: MOD_COMPONENT.to_owned(),
        bytes: bytes.to_vec(),
    }
}

fn mob_count(ecs: &mut EcsWorld) -> usize {
    ecs.world.query::<&MobSpeciesId>().iter(&ecs.world).count()
}

#[test]
fn save_voxel_entities_round_trip_native_mod_and_resized_components() {
    let world = TemporaryWorld::create();
    let block_names = living_names().blocks;
    let mut ecs = ecs_with_components(4);
    let lamp = spawn_voxel(&mut ecs, [1, 2, 3]);
    ecs.world.entity_mut(lamp).insert((
        DynamicVoxelLight {
            intensity_scale: 0.5,
            range_scale: 0.75,
            flicker_boost: 0.1,
            active: 1,
        },
        FuelBurner::default(),
    ));
    insert_mod_component(&mut ecs, lamp, &77u32.to_le_bytes());
    let broken = spawn_voxel(&mut ecs, [2, 2, 3]);
    insert_mod_component(&mut ecs, broken, &5u32.to_le_bytes());
    let expected = capture_voxel_records(&ecs.world);
    assert_eq!(expected.len(), 2);
    assert_eq!(expected[0].dynamic_components.len(), 2);

    let mut session = world.open(&living_names());
    let broken_index = voxel_chunk_and_index([2, 2, 3]).1 as u16;
    let chunks = HashMap::from([([0, 0, 0], chunk_edits(&[(broken_index, 0)]))]);
    let captured = capture_ecs_state(&mut ecs, &block_names).unwrap();
    assert_eq!(capture_voxel_records(&ecs.world), expected);
    save_once(&mut session, captured, &chunks);
    drop(session);

    let mut session = world.open(&living_names());
    assert_eq!(session.records.voxel_entities, expected[..1]);
    let mut resized = restored_ecs(&session, 8);
    hydrate_chunk(&mut resized.world, [0, 0, 0]);
    let entity = resized
        .world
        .resource::<crate::stateful_voxel::VoxelEntityIndex>()
        .get([1, 2, 3])
        .unwrap();
    let registered = resized
        .world
        .resource::<ComponentRegistry>()
        .get_by_name(MOD_COMPONENT)
        .unwrap()
        .component_id;
    assert!(resized.world.entity(entity).get_by_id(registered).is_err());
    assert!(resized.world.get::<FuelBurner>(entity).is_some());
    assert!(resized.world.get::<DynamicVoxelLight>(entity).is_some());
    let captured = capture_ecs_state(&mut resized, &block_names).unwrap();
    let chunks = session.edits.store.snapshot();
    save_once(&mut session, captured, &chunks);
    drop(session);

    let session = world.open(&living_names());
    let mut original = restored_ecs(&session, 4);
    hydrate_chunk(&mut original.world, [0, 0, 0]);
    assert_eq!(capture_voxel_records(&original.world), expected[..1]);
}

#[test]
fn save_voxel_entities_of_missing_blocks_and_components_are_preserved() {
    let world = TemporaryWorld::create();
    let block_names = living_names().blocks;
    let mut session = world.open(&living_names());
    let mut ecs = ecs_with_components(4);
    let lamp = spawn_voxel(&mut ecs, [1, 2, 3]);
    insert_mod_component(&mut ecs, lamp, &9u32.to_le_bytes());
    let lamp_index = voxel_chunk_and_index([1, 2, 3]).1 as u16;
    let chunks = HashMap::from([([0, 0, 0], chunk_edits(&[(lamp_index, 2)]))]);
    let captured = capture_ecs_state(&mut ecs, &block_names).unwrap();
    save_once(&mut session, captured, &chunks);
    drop(session);

    let without_mod = ContentNames {
        blocks: vec!["core:air".to_owned(), "core:stone".to_owned()],
        ..living_names()
    };
    let mut session = world.open(&without_mod);
    assert!(session.records.voxel_entities.is_empty());
    let chunks = session.edits.store.snapshot();
    save_once(&mut session, EcsCapture::default(), &chunks);
    drop(session);

    let session = world.open(&living_names());
    assert_eq!(session.records.voxel_entities.len(), 1);
    assert_eq!(
        session.records.voxel_entities[0].dynamic_components,
        [component(&9u32.to_le_bytes())]
    );
}

fn post_registry() -> MultiblockRegistry {
    let mut assets = MultiblockAssetsView::from_voxel_assets(&Default::default());
    assets.structure_definitions = vec![vox_vpack::StructureDefinition {
        kind: vox_vpack::STRUCTURE_KIND_STATIC,
        event_mask: vox_vpack::STRUCTURE_EVENT_ON_BROKEN | vox_vpack::STRUCTURE_EVENT_ON_SPAWN,
        size: [1, 3, 1],
        ..Default::default()
    }];
    assets.structure_handlers = vec![String::new()];
    assets.structure_voxels = vec![u32::from(STRUCTURE_BLOCK); 3];
    assets.biome_structures = vec![vox_vpack::BiomeStructureEntry {
        structure_index: 0,
        spawn_chance_per_mille: 1000,
        min_terrain_y: 0,
        max_terrain_y: 1000,
    }];
    assets.biomes = vec![BiomeDefinition {
        packed_structures: 1 << 16,
        ..BiomeDefinition::default()
    }];
    assets.can_use_cpu_worldgen_parity = false;
    MultiblockRegistry::new(assets)
}

fn stamp_chunk(registry: &mut MultiblockRegistry, edits: &WorldEditStore) {
    let probed: Vec<_> = registry
        .collect_missing_cell_columns(&[[0, 0, 0]])
        .into_iter()
        .map(|(cell, _)| (cell, 10, 0))
        .collect();
    registry.insert_probed_cell_columns(&probed);
    let tasks = [GenerationTask {
        coordinate: [0, 0, 0],
        storage_slot_index: 0,
        generation: 1,
        mirror_ring_slot: -1,
        export_only: false,
        clear_empty: false,
        keep_slot_if_empty: false,
        enqueued_instant: Instant::now(),
    }];
    let mut jobs = vec![StampChunkJob::default(); 1];
    let mut packed_edits = vec![0u32; CHUNK_VOXEL_COUNT];
    registry.build_full_batch_stamps(
        0,
        1,
        &tasks,
        &[],
        jobs.as_mut_ptr(),
        packed_edits.as_mut_ptr(),
        edits,
    );
}

fn structure_blocks(registry: &MultiblockRegistry) -> BTreeMap<[i32; 3], u16> {
    registry
        .instances
        .iter()
        .filter(|header| header.active)
        .flat_map(|header| header.local_blocks.iter())
        .map(|(&world_voxel, &block_id)| (world_voxel, block_id))
        .collect()
}

fn record_block(edits: &mut WorldEditStore, world_voxel: [i32; 3], block_id: u16) {
    let (chunk, voxel_index) = voxel_chunk_and_index(world_voxel);
    edits.record(chunk, voxel_index as u16, block_id);
}

#[test]
fn save_structures_keep_broken_generated_and_spawned_blocks() {
    let world = TemporaryWorld::create();
    let mut registry = post_registry();
    let mut edits = WorldEditStore::default();
    stamp_chunk(&mut registry, &edits);
    registry.on_chunk_activated([0, 0, 0]);
    let generated = *structure_blocks(&registry).keys().next().unwrap();
    record_block(&mut edits, generated, 0);
    registry.on_external_voxel_edit(generated, 0);
    let (handle, immediate) = registry.spawn(0, [5, 20, 5], 0, 7, STRUCTURE_HANDLER_INVALID);
    for mutation in immediate {
        record_block(&mut edits, mutation.world_voxel, mutation.block_id);
    }
    record_block(&mut edits, [5, 21, 5], 2);
    registry.on_external_voxel_edit([5, 21, 5], 2);
    record_block(&mut edits, [5, 22, 5], 0);
    registry.on_external_voxel_edit([5, 22, 5], 0);
    assert_eq!(registry.get_voxel(handle, [5, 21, 5]), Some(2));
    let expected = structure_blocks(&registry);
    assert!(!expected.contains_key(&generated));

    let mut session = world.open(&living_names());
    let capture = collect_voxel_capture(
        &edits,
        &Mutex::new(EditManager::new()),
        &Mutex::new(registry),
        &crate::block_provenance::BlockProvenanceStore::default(),
    );
    save_capture(&mut session, EcsCapture::default(), &capture, None);
    drop(session);

    let session = world.open(&living_names());
    assert_eq!(session.edits.spawned_structures.len(), 1);
    assert!(session.records.structures.is_empty());
    let mut restored = post_registry();
    restored.restore_spawned_structures(&session.edits.spawned_structures);
    stamp_chunk(&mut restored, &session.edits.store);
    restored.on_chunk_activated([0, 0, 0]);
    restored.reactivate_spawned_structures([0, 0, 0], &session.edits.store);
    restored.reactivate_spawned_structures([0, 0, 0], &session.edits.store);
    assert_eq!(structure_blocks(&restored), expected);
    let mut events = Vec::new();
    restored.drain_lifecycle_outbox(&mut events);
    assert!(
        events
            .iter()
            .all(|event| matches!(event, WorldLifecycleEvent::StructureSpawned { .. }))
    );
}

#[test]
fn save_structures_keep_entity_components_and_missing_definitions() {
    let world = TemporaryWorld::create();
    let block_names = living_names().blocks;
    let instance = StructureInstanceRef {
        structure_id: 0,
        instance_index: 3,
        instance_generation: 1,
        rotation_yaw: 0,
        anchor: [40, 10, -3],
    };
    let mut ecs = ecs_with_components(4);
    restore_structure_records(
        &mut ecs.world,
        BTreeMap::from([(
            (0, instance.anchor),
            crate::stateful_voxel::DormantStructureRecord {
                last_simulated_tick: 12,
                dynamic_components: vec![component(&3u32.to_le_bytes())],
            },
        )]),
    );
    let entity = spawn_or_hydrate_structure_entity(&mut ecs.world, instance, &[]).unwrap();
    assert!(ecs.world.get::<StructureInstance>(entity).is_some());
    let expected = capture_structure_records(&ecs.world);
    let mut session = world.open(&living_names());
    let captured = capture_ecs_state(&mut ecs, &block_names).unwrap();
    save_once(&mut session, captured, &HashMap::new());
    assert!(ecs.world.get::<StructureInstance>(entity).is_some());
    drop(session);

    let without_structure = ContentNames {
        structures: Vec::new(),
        ..living_names()
    };
    let mut session = world.open(&without_structure);
    assert!(session.records.structures.is_empty());
    save_once(&mut session, EcsCapture::default(), &HashMap::new());
    drop(session);

    let session = world.open(&living_names());
    let mut restored = restored_ecs(&session, 4);
    spawn_or_hydrate_structure_entity(&mut restored.world, instance, &[]).unwrap();
    assert_eq!(capture_structure_records(&restored.world), expected);
    dehydrate_structure_entity(&mut restored.world, instance);
    assert_eq!(capture_structure_records(&restored.world), expected);
}

#[test]
fn save_mobs_keep_the_count_across_two_loads() {
    let world = TemporaryWorld::create();
    let block_names = living_names().blocks;
    let mut ecs = ecs_with_components(4);
    ecs.world
        .resource_mut::<crate::mob::MobSpawnerState>()
        .seeded_once = true;
    let vitals = MobVitals {
        health: 0.5,
        ai_phase: 3,
        ..MobVitals::default()
    };
    let ground =
        spawn_mob_entity(&mut ecs.world, 0, Vec3::new(4.5, 33.0, 4.5), 1.0, vitals).unwrap();
    insert_mod_component(&mut ecs, ground, &8u32.to_le_bytes());
    spawn_mob_entity(&mut ecs.world, 0, Vec3::new(-40.0, 5.0, 4.5), 0.0, vitals).unwrap();
    spawn_mob_entity(
        &mut ecs.world,
        0,
        Vec3::new(f32::NAN, 5.0, 4.5),
        0.0,
        vitals,
    )
    .unwrap();

    let mut session = world.open(&living_names());
    let captured = capture_ecs_state(&mut ecs, &block_names).unwrap();
    assert_eq!(mob_count(&mut ecs), 3);
    save_once(&mut session, captured, &HashMap::new());
    drop(session);

    let mut session = world.open(&living_names());
    assert_eq!(session.records.mobs.len(), 2);
    assert!(session.restored.simulation.unwrap().mobs_seeded);
    let mut restored = restored_ecs(&session, 4);
    MobChunkIndex::default().hydrate_chunk(&mut restored.world, [0, 0, 0]);
    assert_eq!(mob_count(&mut restored), 1);
    assert_eq!(
        restored
            .world
            .resource::<DormantEntityStore>()
            .chunk_record_count([-2, 0, 0]),
        1
    );
    let captured = capture_ecs_state(&mut restored, &block_names).unwrap();
    save_once(&mut session, captured, &HashMap::new());
    drop(session);

    let session = world.open(&living_names());
    let mobs = &session.records.mobs;
    assert_eq!(mobs.len(), 2);
    let ground = mobs.iter().find(|mob| mob.position.x > 0.0).unwrap();
    assert_eq!(ground.vitals, vitals);
    assert_eq!(ground.yaw_radians, 1.0);
    assert_eq!(ground.dynamic_components, [component(&8u32.to_le_bytes())]);
}

#[test]
fn save_mobs_of_a_missing_species_are_preserved() {
    let world = TemporaryWorld::create();
    let block_names = living_names().blocks;
    let mut ecs = ecs_with_components(4);
    spawn_mob_entity(
        &mut ecs.world,
        0,
        Vec3::new(1.0, 2.0, 3.0),
        0.0,
        MobVitals::default(),
    )
    .unwrap();
    let mut session = world.open(&living_names());
    let captured = capture_ecs_state(&mut ecs, &block_names).unwrap();
    save_once(&mut session, captured, &HashMap::new());
    drop(session);

    let without_species = ContentNames {
        mobs: vec!["core:other".to_owned()],
        ..living_names()
    };
    let mut session = world.open(&without_species);
    assert!(session.records.mobs.is_empty());
    save_once(&mut session, EcsCapture::default(), &HashMap::new());
    drop(session);
    assert_eq!(world.open(&living_names()).records.mobs.len(), 1);
}

fn filled_fluid() -> FluidManager {
    let mut fluid = FluidManager::new(8, 1024);
    for (world_voxel, mass) in [([1, 1, 1], 1000), ([2, 1, 1], 500), ([40, 1, 1], 700)] {
        fluid.add_mass(world_voxel, 1, mass);
    }
    fluid.add_mass([70, 1, 1], 1, 100);
    fluid.release_dense_page([2, 0, 0], crate::voxel_fluid::FluidChunkStorage::Drained);
    fluid.dehydrate_chunk([1, 0, 0]);
    fluid
}

fn restored_mass(session: &OpenedSession) -> (u64, bool) {
    let mut fluid = FluidManager::new(8, 1024);
    for (coordinate, runs) in &session.edits.fluids {
        fluid.dormant_store.restore_chunk(*coordinate, runs.clone());
    }
    let drained = fluid.dormant_store.is_chunk_drained([2, 0, 0]);
    for coordinate in session.edits.fluids.keys() {
        fluid.hydrate_chunk(*coordinate);
    }
    (fluid.total_dense_mass(), drained)
}

#[test]
fn save_fluids_keep_total_mass_and_drained_chunks() {
    let world = TemporaryWorld::create();
    let mut session = world.open(&living_names());
    save_capture(
        &mut session,
        EcsCapture::default(),
        &VoxelCapture::default(),
        Some(filled_fluid().capture_chunks(|_, _| false)),
    );
    drop(session);

    let mut session = world.open(&living_names());
    assert_eq!(restored_mass(&session), (2200, true));
    save_once(&mut session, EcsCapture::default(), &HashMap::new());
    drop(session);

    let without_fluid = ContentNames {
        fluids: vec!["core:none".to_owned()],
        ..living_names()
    };
    let mut session = world.open(&without_fluid);
    assert_eq!(restored_mass(&session).0, 0);
    save_capture(
        &mut session,
        EcsCapture::default(),
        &VoxelCapture::default(),
        Some(Default::default()),
    );
    drop(session);

    let session = world.open(&living_names());
    assert_eq!(restored_mass(&session).0, 2200);
}

#[test]
fn save_fluids_round_trip_through_the_fluid_thread() {
    let expected = filled_fluid().capture_chunks(|_, _| false);
    let bridge = Arc::new(FluidBridge::new());
    let job_system = Arc::new(JobSystem::new(2));
    let worker = spawn_fluid_worker(
        Arc::clone(&bridge),
        Arc::new(parking_lot::RwLock::new(MirrorManager::new(4, 2))),
        0,
        None,
        8,
        1024,
        20,
        RegionGate::for_saved_world(true),
        Arc::clone(&job_system),
    );
    for region in [[0, 0, 0], [0, 0, 1]] {
        let chunks = expected
            .iter()
            .filter(|(chunk, _)| vox_save::region_of_chunk(**chunk) == region)
            .map(|(&chunk, runs)| (chunk, runs.clone()))
            .collect();
        bridge.enqueue_restore_region(region, chunks, HashMap::new(), Arc::new(Vec::new()));
    }
    let captured = bridge
        .request_capture()
        .recv_timeout(Duration::from_secs(10));
    bridge.request_stop();
    worker.join().unwrap();
    job_system.shutdown();
    assert_eq!(captured.unwrap(), expected);
}

#[test]
fn save_world_controller_round_trips_every_living_section() {
    let world = TemporaryWorld::create();
    let block_names = living_names().blocks;
    let mut ecs = ecs_with_components(4);
    let lamp = spawn_voxel(&mut ecs, [1, 2, 3]);
    insert_mod_component(&mut ecs, lamp, &1u32.to_le_bytes());
    spawn_mob_entity(
        &mut ecs.world,
        0,
        Vec3::new(1.0, 2.0, 3.0),
        0.0,
        MobVitals::default(),
    )
    .unwrap();
    restore_structure_records(
        &mut ecs.world,
        BTreeMap::from([(
            (0, [4, 5, 6]),
            crate::stateful_voxel::DormantStructureRecord {
                last_simulated_tick: 2,
                dynamic_components: Vec::new(),
            },
        )]),
    );
    let mut session = world.open(&living_names());
    let captured = capture_ecs_state(&mut ecs, &block_names).unwrap();
    save_capture(
        &mut session,
        captured,
        &VoxelCapture::default(),
        Some(filled_fluid().capture_chunks(|_, _| false)),
    );
    drop(session);

    let empty_content = ContentNames {
        blocks: vec!["core:air".to_owned()],
        ..ContentNames::default()
    };
    let mut session = world.open(&empty_content);
    save_once(&mut session, EcsCapture::default(), &HashMap::new());
    drop(session);

    let session = world.open(&living_names());
    assert_eq!(session.records.voxel_entities.len(), 1);
    assert_eq!(session.records.structures.len(), 1);
    assert_eq!(session.records.mobs.len(), 1);
    assert_eq!(restored_mass(&session), (2200, true));
    let mut restored = restored_ecs(&session, 4);
    assert_eq!(
        restored
            .world
            .resource::<DormantVoxelStore>()
            .chunk_record_count([0, 0, 0]),
        1
    );
    let recaptured = capture_ecs_state(&mut restored, &block_names).unwrap();
    assert_eq!(
        recaptured.records.voxel_entities,
        session.records.voxel_entities
    );
}

struct FakeWorld {
    camera_chunk: ChunkCoordinate,
    store: WorldEditStore,
    records: EcsRecords,
    structures: Vec<SpawnedStructure>,
    open_regions: HashSet<RegionCoordinate>,
    closing_regions: Vec<RegionCoordinate>,
    mob_regions: HashSet<RegionCoordinate>,
}

impl FakeWorld {
    fn new() -> Self {
        Self {
            camera_chunk: [8, 8, 8],
            store: WorldEditStore::default(),
            records: EcsRecords::default(),
            structures: Vec::new(),
            open_regions: HashSet::new(),
            closing_regions: Vec::new(),
            mob_regions: HashSet::new(),
        }
    }

    fn edit(&mut self, chunk: ChunkCoordinate, voxel_index: u16, block_id: u16) {
        self.store.record(chunk, voxel_index, block_id);
    }

    fn block(&self, chunk: ChunkCoordinate, voxel_index: u16) -> Option<u16> {
        self.store
            .chunk(chunk)
            .and_then(|edits| edits.block(voxel_index))
    }

    fn parts(voxel: VoxelCapture, records: EcsRecords) -> SaveParts {
        let (sender, receiver) = mpsc::channel();
        sender.send(voxel).unwrap();
        SaveParts {
            ecs: EcsCapture {
                records,
                ..EcsCapture::default()
            },
            voxel: receiver,
            fluid: None,
        }
    }
}

impl RegionOwners for FakeWorld {
    fn camera_chunk(&self) -> ChunkCoordinate {
        self.camera_chunk
    }

    fn load_radius(&self) -> i32 {
        4
    }

    fn restore_region(&mut self, region: RegionCoordinate, content: WorldContent) {
        assert!(self.open_regions.insert(region));
        self.store.restore(content.voxel.chunks);
        self.structures.extend(content.voxel.spawned_structures);
        self.records.mobs.extend(content.records.mobs);
        self.records.chunk_ticks.extend(content.records.chunk_ticks);
    }

    fn close_region(&mut self, region: RegionCoordinate) {
        self.closing_regions.push(region);
    }

    fn reopen_region(&mut self, region: RegionCoordinate) {
        self.closing_regions.retain(|&closing| closing != region);
    }

    fn take_quiet_regions(&mut self) -> Vec<RegionCoordinate> {
        std::mem::take(&mut self.closing_regions)
    }

    fn extract_region(&mut self, region: RegionCoordinate) -> SaveParts {
        assert!(self.open_regions.remove(&region));
        let region_of_voxel =
            |world_voxel| vox_save::region_of_chunk(voxel_chunk_and_index(world_voxel).0);
        let voxel = VoxelCapture {
            chunks: self.store.extract_region(region),
            player_blocks: HashMap::new(),
            spawned_structures: self
                .structures
                .extract_if(.., |structure| region_of_voxel(structure.anchor) == region)
                .collect(),
        };
        let mobs = self
            .records
            .mobs
            .extract_if(.., |mob| {
                region_of_voxel(mob.position.floor().as_ivec3().to_array()) == region
            })
            .collect();
        Self::parts(
            voxel,
            EcsRecords {
                mobs,
                ..EcsRecords::default()
            },
        )
    }

    fn active_mob_regions(&mut self) -> HashSet<RegionCoordinate> {
        self.mob_regions.clone()
    }

    fn capture(&mut self) -> Option<SaveParts> {
        Some(Self::parts(
            VoxelCapture {
                chunks: self.store.snapshot(),
                player_blocks: HashMap::new(),
                spawned_structures: self.structures.clone(),
            },
            self.records.clone(),
        ))
    }
}

fn run_until(
    controller: &mut WorldSaveController,
    fake: &mut FakeWorld,
    is_done: impl Fn(&WorldSaveController, &FakeWorld) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        controller.update_with_owners(Instant::now(), 0, fake);
        if is_done(controller, fake) {
            return;
        }
        assert!(Instant::now() < deadline, "o ciclo das regioes parou");
        thread::sleep(Duration::from_millis(1));
    }
}

fn travel(
    controller: &mut WorldSaveController,
    fake: &mut FakeWorld,
    camera_chunk: ChunkCoordinate,
) {
    fake.camera_chunk = camera_chunk;
    let destination = vox_save::region_of_chunk(camera_chunk);
    run_until(controller, fake, |_, fake| {
        fake.open_regions == HashSet::from([destination])
    });
}

fn save_fake(controller: &mut WorldSaveController, fake: &mut FakeWorld) {
    controller.request_save();
    run_until(controller, fake, |controller, _| {
        controller.status() == WorldSaveStatus::Saved
    });
}

fn mob_at(position: [f32; 3]) -> DormantMobRecord {
    DormantMobRecord {
        species_id: 0,
        position: Vec3::from_array(position),
        yaw_radians: 0.0,
        vitals: MobVitals::default(),
        dynamic_components: Vec::new(),
    }
}

const HOME: ChunkCoordinate = [8, 8, 8];
const AWAY: ChunkCoordinate = [72, 8, 8];
const FAR_AWAY: ChunkCoordinate = [136, 8, 8];

#[test]
fn save_regions_edit_leave_return_save_and_reopen_keeps_everything() {
    let world = TemporaryWorld::create();
    let mut session = world.session(&living_names());
    let mut fake = FakeWorld::new();
    travel(&mut session.controller, &mut fake, HOME);
    fake.edit([1, 1, 1], 7, 2);
    fake.records.mobs.push(mob_at([40.0, 40.0, 40.0]));
    fake.structures.push(SpawnedStructure {
        definition_index: 0,
        anchor: [33, 34, 35],
        rotation_yaw: 1,
        instance_seed: 9,
    });

    travel(&mut session.controller, &mut fake, AWAY);
    assert_eq!(fake.store.voxel_count(), 0);
    assert!(fake.records.mobs.is_empty() && fake.structures.is_empty());
    assert!(region_files(&world.path).is_empty());

    travel(&mut session.controller, &mut fake, HOME);
    assert_eq!(fake.block([1, 1, 1], 7), Some(2));
    assert_eq!(fake.records.mobs.len(), 1);
    assert_eq!(fake.structures.len(), 1);
    fake.edit([1, 1, 1], 8, 1);

    travel(&mut session.controller, &mut fake, AWAY);
    fake.edit([72, 8, 8], 3, 1);
    save_fake(&mut session.controller, &mut fake);
    assert!(session.controller.residency.catalog().detached().is_empty());
    travel(&mut session.controller, &mut fake, FAR_AWAY);
    save_fake(&mut session.controller, &mut fake);
    drop(session);

    let mut session = world.session(&living_names());
    let mut fake = FakeWorld::new();
    travel(&mut session.controller, &mut fake, HOME);
    assert_eq!(fake.store.voxel_count(), 2);
    assert_eq!(fake.block([1, 1, 1], 7), Some(2));
    assert_eq!(fake.block([1, 1, 1], 8), Some(1));
    assert_eq!(fake.records.mobs.len(), 1);
    assert_eq!(fake.structures.len(), 1);
    travel(&mut session.controller, &mut fake, AWAY);
    assert_eq!(fake.store.voxel_count(), 1);
    assert_eq!(fake.block([72, 8, 8], 3), Some(1));
}

#[test]
fn save_regions_far_from_the_player_are_neither_loaded_nor_rewritten() {
    let world = TemporaryWorld::create();
    let mut manifest = WorldManifest::new("teste", 4321, 0);
    manifest.palettes.blocks.index_of_or_insert("core:stone");
    let regions = (0..200)
        .map(|region_x| {
            let mut data = RegionData::default();
            data.voxel_edits.insert(
                [region_x * 16, 0, 0],
                vec![SavedVoxelEdit {
                    voxel_index: 5,
                    block: 0,
                }],
            );
            ([region_x, 0, 0], data)
        })
        .collect();
    world.commit(manifest, &regions);
    let mut before = region_files(&world.path);
    before.sort();

    let mut session = world.session(&full_names());
    let mut fake = FakeWorld::new();
    travel(&mut session.controller, &mut fake, HOME);
    assert_eq!(fake.store.voxel_count(), 1);
    save_fake(&mut session.controller, &mut fake);
    travel(&mut session.controller, &mut fake, AWAY);
    assert_eq!(fake.store.voxel_count(), 1);
    assert!(session.controller.residency.catalog().detached().is_empty());
    save_fake(&mut session.controller, &mut fake);
    drop(session);

    let mut after = region_files(&world.path);
    after.sort();
    assert_eq!(after, before);
    for (&region, data) in &regions {
        assert_eq!(&world.region(region), data);
    }
}

#[test]
fn save_regions_receive_changes_made_while_they_are_absent() {
    let world = TemporaryWorld::create();
    let mut session = world.session(&living_names());
    let mut fake = FakeWorld::new();
    travel(&mut session.controller, &mut fake, HOME);
    fake.edit([1, 1, 1], 7, 2);
    fake.edit([1, 1, 1], 8, 2);
    travel(&mut session.controller, &mut fake, AWAY);
    fake.edit([1, 1, 1], 8, 1);
    save_fake(&mut session.controller, &mut fake);
    drop(session);

    let mut session = world.session(&living_names());
    let mut fake = FakeWorld::new();
    travel(&mut session.controller, &mut fake, HOME);
    assert_eq!(fake.block([1, 1, 1], 7), Some(2));
    assert_eq!(fake.block([1, 1, 1], 8), Some(1));
}

#[test]
fn save_regions_with_a_wandering_mob_are_loaded_before_the_save() {
    let world = TemporaryWorld::create();
    let mut session = world.session(&living_names());
    let mut fake = FakeWorld::new();
    travel(&mut session.controller, &mut fake, HOME);
    fake.records.mobs.push(mob_at([40.0, 40.0, 40.0]));
    travel(&mut session.controller, &mut fake, AWAY);
    save_fake(&mut session.controller, &mut fake);

    fake.records.mobs.push(mob_at([50.0, 40.0, 40.0]));
    fake.mob_regions.insert([0, 0, 0]);
    save_fake(&mut session.controller, &mut fake);
    fake.mob_regions.clear();
    travel(&mut session.controller, &mut fake, FAR_AWAY);
    save_fake(&mut session.controller, &mut fake);
    save_fake(&mut session.controller, &mut fake);
    drop(session);
    assert_eq!(world.open(&living_names()).records.mobs.len(), 2);
}

#[test]
fn save_regions_that_cannot_be_read_keep_their_file() {
    let world = TemporaryWorld::create();
    let mut session = world.session(&full_names());
    let mut fake = FakeWorld::new();
    travel(&mut session.controller, &mut fake, HOME);
    fake.edit([1, 1, 1], 7, 2);
    save_fake(&mut session.controller, &mut fake);
    travel(&mut session.controller, &mut fake, AWAY);
    let file = region_files(&world.path).pop().unwrap();
    let valid_bytes = fs::read(&file).unwrap();
    fs::write(&file, b"ilegivel").unwrap();

    fake.camera_chunk = HOME;
    run_until(&mut session.controller, &mut fake, |controller, _| {
        controller.status() == WorldSaveStatus::RegionUnreadable
    });
    assert!(!fake.open_regions.contains(&[0, 0, 0]));
    fake.edit([1, 1, 1], 9, 1);
    session
        .controller
        .save_on_exit_with_owners(Instant::now(), &mut fake)
        .unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"ilegivel");
    fs::write(&file, &valid_bytes).unwrap();
    drop(session);

    let mut session = world.session(&full_names());
    let mut fake = FakeWorld::new();
    travel(&mut session.controller, &mut fake, HOME);
    assert_eq!(fake.block([1, 1, 1], 7), Some(2));
}

#[test]
fn save_regions_emptied_while_away_lose_their_file() {
    let world = TemporaryWorld::create();
    let mut session = world.session(&living_names());
    let mut fake = FakeWorld::new();
    travel(&mut session.controller, &mut fake, HOME);
    fake.records.mobs.push(mob_at([40.0, 40.0, 40.0]));
    save_fake(&mut session.controller, &mut fake);
    fake.records.mobs.clear();
    travel(&mut session.controller, &mut fake, AWAY);
    travel(&mut session.controller, &mut fake, HOME);
    assert!(fake.records.mobs.is_empty());
    travel(&mut session.controller, &mut fake, AWAY);
    session
        .controller
        .save_on_exit_with_owners(Instant::now(), &mut fake)
        .unwrap();
    drop(session);
    let opened = SaveDirectory::open(&world.path).unwrap();
    assert!(opened.session.regions().is_empty());
}
