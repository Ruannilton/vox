use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use glam::Vec3;
use vox_save::{
    PlayerState, RegionData, SaveDirectory, SavedComponent, SavedMob, SavedMod, SavedVoxelEdit,
    SavedVoxelEntity, SimulationState, UnknownSection, WorldManifest,
};
use vox_vpack::BiomeGlobals;

use super::capture::overlay_edits;
use super::content::{encode_voxel_edits, merge_mods};
use super::ecs_state::{EcsCapture, capture_ecs_state};
use super::*;
use crate::chunk_ticker::ChunkTickerRegistry;
use crate::config::Config;
use crate::tick_schedule::SimulationClock;
use crate::voxel_edit::{EditChunkTarget, EditManager, UnconfirmedEdit};
use crate::voxel_types::{EditChunkJob, MAX_EDIT_JOBS_PER_FLUSH, MAX_EDITS_PER_FLUSH};
use crate::wasm_ecs_runtime::WasmFrameContext;
use crate::world_edits::ChunkEdits;

struct TemporaryWorld {
    path: PathBuf,
}

struct FakeCapture {
    ecs: EcsCapture,
    pending: Vec<Sender<VoxelCapture>>,
    taken: usize,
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
        let mut opened = SaveDirectory::open(&self.path).unwrap();
        opened.session.commit(manifest, regions).unwrap();
    }

    fn open(&self, names: &ContentNames) -> WorldSession {
        LoadedWorld::open(&self.path)
            .unwrap()
            .into_session_with(names.clone())
            .unwrap()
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

fn voxels_of(session: &WorldSession, chunk: [i32; 3]) -> Vec<(u16, u16, bool)> {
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
            });
        }
        thread::sleep(Duration::from_millis(2));
        controller.update_with(now, 0, || capture.parts());
    }
}

fn save_once(
    session: &mut WorldSession,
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
fn save_load_refuses_a_block_outside_the_palette() {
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
    let result = LoadedWorld::open(&world.path)
        .unwrap()
        .into_session_with(full_names());
    assert!(matches!(
        result,
        Err(WorldLoadError::BlockOutsidePalette { index: 9 })
    ));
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
            },
            UnconfirmedEdit {
                coordinate: chunk,
                voxel_index: 2,
                block_id: 1,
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

    let opened = SaveDirectory::open(&world.path).unwrap();
    let saved = &opened.regions[&[0, 0, 0]];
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
        captured.chunk_ticks,
        BTreeMap::from([([0, 0, 0], 900), ([5, 0, 0], 20)])
    );
    let mut session = world.open(&full_names());
    save_once(&mut session, captured, &HashMap::new());
    drop(session);

    let session = world.open(&full_names());
    let mut restored = EcsWorld::new();
    restored.spawn_player(Vec3::new(0.5, 80.0, 0.5), 640, 360, &config);
    restore_ecs_state(&mut restored, &session.restored, &block_names);
    let pose = restored.render_pose();
    assert!(
        pose.position
            .abs_diff_eq(Vec3::new(10.5, -3.25, 7.0), 1.0e-4)
    );
    assert_eq!(pose.rotation, Vec3::new(12.0, 45.0, 0.0));
    assert_eq!(restored.selected_block(), 2);
    assert_eq!(restored.world.resource::<SimulationClock>().tick, 900);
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
            ..RestoredState::default()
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
