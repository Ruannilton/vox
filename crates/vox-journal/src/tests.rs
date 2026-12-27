use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::*;

static DIRECTORY_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TemporaryDirectory(PathBuf);

impl TemporaryDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "vox-journal-{}-{}",
            std::process::id(),
            DIRECTORY_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        Self(path)
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

fn start(directory: &Path, budget: usize) -> JournalWriter {
    JournalWriter::start(JournalOptions {
        directory: directory.to_path_buf(),
        queue_budget_bytes: budget,
        flush_interval: Duration::from_millis(1),
    })
    .unwrap()
}

fn update(fields: &[(&'static str, JournalValue)]) -> JournalChange {
    JournalChange::Update(
        fields
            .iter()
            .map(|(name, value)| (Cow::Borrowed(*name), value.clone()))
            .collect(),
    )
}

fn bytes_array(element: ElementKind, layout: ArrayLayout, bytes: Vec<u8>) -> JournalValue {
    JournalValue::Array(JournalArray {
        element,
        components: 1,
        layout,
        bytes,
    })
}

fn chunk() -> SubjectId {
    SubjectId::new(SubjectKind::Chunk, "3_-1_7")
}

#[test]
fn repeated_value_produces_no_record() {
    let directory = TemporaryDirectory::new();
    let writer = start(&directory.0, 1 << 20);
    let player = SubjectId::new(SubjectKind::Player, "player");
    for tick in 0..5 {
        writer.submit(
            player.clone(),
            JournalSource::Main,
            tick,
            update(&[
                ("position", [1.0f32, 2.0, 3.0].into()),
                ("health", f32::NAN.into()),
                ("name", "ruan".into()),
                (
                    "slots",
                    bytes_array(ElementKind::U8, ArrayLayout::Linear, vec![7; 200]),
                ),
            ]),
        );
    }
    let summary = writer.finish();
    assert_eq!(summary.records, 1);
    assert_eq!(summary.subjects, 1);
    assert_eq!(writer.finish(), summary);
    writer.submit(
        player,
        JournalSource::Main,
        9,
        update(&[("name", "x".into())]),
    );
    assert_eq!(writer.finish().records, 1);
    assert!(directory.0.join("player.vjl").is_file());
}

#[test]
fn one_changed_cell_writes_one_block() {
    let directory = TemporaryDirectory::new();
    let writer = start(&directory.0, 1 << 20);
    let mut blocks = vec![0u8; 65536];
    for (tick, value) in [(1, 0u8), (2, 5u8)] {
        blocks[1000] = value;
        writer.submit(
            chunk(),
            JournalSource::VoxelWorker,
            tick,
            update(&[(
                "mirror.blocks",
                bytes_array(
                    ElementKind::BlockId,
                    ArrayLayout::ChunkVoxels,
                    blocks.clone(),
                ),
            )]),
        );
    }
    let summary = writer.finish();
    assert!(summary.bytes_written < 300, "{}", summary.bytes_written);
    let records = JournalReader::open(&directory.0)
        .unwrap()
        .read_records()
        .unwrap();
    assert_eq!(records.len(), 2);
    let RecordKind::Update(changes) = &records[1].kind else {
        panic!("esperava atualização");
    };
    let FieldDelta::Array(delta) = &changes[0].delta else {
        panic!("esperava array");
    };
    assert!(!delta.created);
    assert_eq!(delta.ranges.len(), 1);
    assert_eq!(delta.ranges[0].offset, 960);
    assert_eq!(delta.ranges[0].current.len(), 64);
}

#[test]
fn removed_subject_returns_in_the_same_recording() {
    let directory = TemporaryDirectory::new();
    let writer = start(&directory.0, 1 << 20);
    let mob = SubjectId::new(SubjectKind::Mob, "sheep:1?");
    let submit = |tick, change| writer.submit(mob.clone(), JournalSource::Main, tick, change);
    submit(
        1,
        update(&[("health", 10u32.into()), ("mirror.state", 1u8.into())]),
    );
    submit(
        2,
        JournalChange::ClearFields {
            prefix: "mirror.".into(),
        },
    );
    submit(3, JournalChange::Removed);
    submit(4, JournalChange::Removed);
    submit(5, update(&[("health", 10u32.into())]));
    assert_eq!(writer.finish().records, 4);
    let reader = JournalReader::open(directory.0.join("mobs/sheep_1_.vjl")).unwrap();
    assert_eq!(reader.subjects(), vec![mob.clone()]);
    assert_eq!(reader.state_at(&mob, 1).unwrap().unwrap().len(), 2);
    assert_eq!(reader.state_at(&mob, 2).unwrap().unwrap().len(), 1);
    assert_eq!(reader.state_at(&mob, 3).unwrap(), None);
    assert_eq!(reader.state_at(&mob, 0).unwrap(), None);
    assert_eq!(
        reader.state_at(&mob, 5).unwrap().unwrap()["health"],
        JournalValue::Unsigned(10)
    );
}

#[test]
fn concurrent_submitters_keep_sequences_increasing_and_colliding_names_apart() {
    let directory = TemporaryDirectory::new();
    let writer = Arc::new(start(&directory.0, 256));
    let names = ["a:b", "a?b", "A_B", "CON"];
    let threads: Vec<_> = names
        .into_iter()
        .map(|name| {
            let writer = Arc::clone(&writer);
            thread::spawn(move || {
                for tick in 0..200u64 {
                    let subject = SubjectId::new(SubjectKind::Entity, name);
                    writer.submit(
                        subject,
                        JournalSource::Main,
                        tick,
                        update(&[("tick", tick.into())]),
                    );
                }
                let large = bytes_array(ElementKind::U8, ArrayLayout::Linear, vec![1; 4096]);
                writer.submit(
                    SubjectId::new(SubjectKind::Game, "game"),
                    JournalSource::Main,
                    200,
                    update(&[("large", large)]),
                );
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let summary = writer.finish();
    assert_eq!(summary.error, None);
    assert_eq!(summary.subjects, 5);
    let output = directory.0.join("texto");
    let reader = JournalReader::open(&directory.0).unwrap();
    let records = reader.read_records().unwrap();
    assert_eq!(records.len(), 801);
    assert!(
        records
            .windows(2)
            .all(|pair| pair[0].sequence < pair[1].sequence)
    );
    assert!(reader.warnings().is_empty());
    render(|sink| write_text(&reader, &ReportFilters::default(), Some(&output), sink));
    assert_eq!(fs::read_dir(output.join("entities")).unwrap().count(), 4);
}

#[test]
fn many_subjects_written_together_keep_every_change() {
    let folder = TemporaryDirectory::new();
    let writer = start(&folder.0, 1 << 20);
    let subject = |index: u64| SubjectId::new(SubjectKind::Chunk, format!("{index}_0_0"));
    for tick in 0..20u64 {
        for index in 0..500u64 {
            writer.submit(
                subject(index),
                JournalSource::VoxelWorker,
                tick,
                update(&[("value", JournalValue::Unsigned(tick * 1000 + index))]),
            );
        }
    }
    let summary = writer.finish();
    assert_eq!(summary.error, None);
    assert_eq!((summary.subjects, summary.records), (500, 10_000));
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    assert_eq!(fs::read_dir(folder.0.join("chunks")).unwrap().count(), 500);

    let reader = JournalReader::open(&folder.0).expect("leitura");
    for index in [0, 7, 255, 499] {
        for tick in [0, 9, 19] {
            let state = reader
                .state_at(&subject(index), tick)
                .expect("estado")
                .expect("chunk gravado");
            assert_eq!(state["value"], JournalValue::Unsigned(tick * 1000 + index));
        }
    }
}

#[test]
fn unfinished_recording_is_readable_and_can_be_separated() {
    let live = TemporaryDirectory::new();
    let crashed = TemporaryDirectory::new();
    let writer = start(&live.0, 1 << 20);
    let subject = |index: u64| SubjectId::new(SubjectKind::Chunk, format!("{index}_0_0"));
    for tick in 0..4u64 {
        for index in 0..50u64 {
            writer.submit(
                subject(index),
                JournalSource::VoxelWorker,
                tick,
                update(&[("value", (tick * 100 + index).into())]),
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
    fs::create_dir_all(crashed.0.join("chunks")).unwrap();
    fs::write(crashed.0.join("chunks/incompleto.vjl"), b"VOX").unwrap();
    let grouped = live.0.join("chunks.vjl");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        fs::copy(&grouped, crashed.0.join("chunks.vjl")).unwrap();
        let count = JournalReader::open(&crashed.0)
            .map_or(0, |reader| reader.read_records().unwrap().len());
        if count == 200 {
            break;
        }
        assert!(Instant::now() < deadline, "{count} registros");
        thread::sleep(Duration::from_millis(5));
    }
    let grouped_records = JournalReader::open(&crashed.0)
        .unwrap()
        .read_records()
        .unwrap();
    assert_eq!(separate_subjects(&crashed.0).unwrap(), 50);
    assert!(!crashed.0.join("chunks.vjl").exists());
    let reader = JournalReader::open(&crashed.0).unwrap();
    assert_eq!(reader.read_records().unwrap(), grouped_records);
    assert!(reader.warnings().is_empty());
    assert_eq!(writer.finish().separation_error, None);
}

#[test]
fn input_output_error_never_blocks_submit() {
    let directory = TemporaryDirectory::new();
    let writer = start(&directory.0, 64);
    fs::create_dir(directory.0.join("chunks.vjl")).unwrap();
    for tick in 0..5000u64 {
        writer.submit(
            chunk(),
            JournalSource::Main,
            tick,
            update(&[("tick", tick.into())]),
        );
    }
    let summary = writer.finish();
    assert!(summary.error.unwrap().contains("chunks"));
}

#[test]
fn truncated_file_stops_at_the_last_whole_record() {
    let directory = TemporaryDirectory::new();
    let writer = start(&directory.0, 1 << 20);
    for tick in 1..=3u64 {
        writer.submit(
            chunk(),
            JournalSource::Main,
            tick,
            update(&[("tick", tick.into())]),
        );
    }
    writer.finish();
    let path = directory.0.join("chunks/3_-1_7.vjl");
    let original = fs::read(&path).unwrap();
    for cut in [1, 7, 12] {
        fs::write(&path, &original[..original.len() - cut]).unwrap();
        let reader = JournalReader::open(&directory.0).unwrap();
        assert_eq!(reader.read_records().unwrap().len(), 2, "corte {cut}");
        assert!(!reader.warnings().is_empty());
    }
    let mut previous = 3;
    for length in (0..original.len()).rev() {
        fs::write(&path, &original[..length]).unwrap();
        let count = JournalReader::open(&directory.0)
            .map_or(0, |reader| reader.read_records().unwrap().len());
        assert!(count <= previous, "tamanho {length}");
        previous = count;
    }
    assert_eq!(previous, 0);
    let mut corrupted = original.clone();
    *corrupted.last_mut().unwrap() ^= 1;
    fs::write(&path, corrupted).unwrap();
    let reader = JournalReader::open(&directory.0).unwrap();
    assert_eq!(reader.read_records().unwrap().len(), 2);
    assert_eq!(reader.warnings().len(), 1);
}

#[test]
fn reconstructed_state_matches_the_model() {
    let directory = TemporaryDirectory::new();
    let writer = start(&directory.0, 4096);
    let mut random = Random(0x1234_5678_9ABC_DEF1);
    let names = [
        "number",
        "vector",
        "mirror.blocks",
        "mirror.heights",
        "vram",
    ];
    let mut model: BTreeMap<String, JournalValue> = BTreeMap::new();
    let mut window = vec![0u8; 1000];
    let mut snapshots = Vec::new();
    for tick in 0..600u64 {
        match random.below(20) {
            0 => {
                writer.submit(
                    chunk(),
                    JournalSource::Main,
                    tick,
                    JournalChange::ClearFields {
                        prefix: "mirror.".into(),
                    },
                );
                model.retain(|name, _| !name.starts_with("mirror."));
            }
            1 => {
                writer.submit(chunk(), JournalSource::Main, tick, JournalChange::Removed);
                model.clear();
                window.fill(0);
            }
            _ => {
                let name = names[random.below(names.len() as u64) as usize];
                let value = match name {
                    "number" => JournalValue::Signed(random.below(3) as i64 - 1),
                    "vector" => JournalValue::FloatVector([random.below(2) as f32, -0.0, 0.0]),
                    "vram" => {
                        if !model.contains_key(name) {
                            window.fill(0);
                        }
                        let offset = random.below(15) as usize * 64 + random.below(2) as usize * 3;
                        let length = (random.below(200) as usize).min(window.len() - offset);
                        let fill = random.below(3) as u8;
                        window[offset..offset + length].fill(fill);
                        JournalValue::Window(ArrayWindow {
                            element: ElementKind::U8,
                            total_bytes: window.len() as u64,
                            offset: offset as u64,
                            bytes: vec![fill; length],
                        })
                    }
                    _ => {
                        let length = if random.below(30) == 0 { 700 } else { 640 };
                        let mut bytes = match model.get(name) {
                            Some(JournalValue::Array(array)) => array.bytes.clone(),
                            _ => vec![0; length],
                        };
                        bytes.resize(length, 0);
                        for _ in 0..random.below(4) {
                            let start = random.below(600) as usize;
                            let run = random.below(100) as usize;
                            let end = (start + run).min(length);
                            let period = 1 + random.below(9) as usize;
                            let seed = random.below(250) as u8;
                            for (index, byte) in bytes[start..end].iter_mut().enumerate() {
                                *byte = seed.wrapping_add((index % period) as u8);
                            }
                        }
                        bytes_array(ElementKind::BlockId, ArrayLayout::ChunkVoxels, bytes)
                    }
                };
                writer.submit(
                    chunk(),
                    JournalSource::Main,
                    tick,
                    JournalChange::Update(vec![(name.into(), value.clone())]),
                );
                let expected = if name == "vram" {
                    bytes_array(ElementKind::U8, ArrayLayout::Linear, window.clone())
                } else {
                    value
                };
                model.insert(name.to_owned(), expected);
            }
        }
        snapshots.push(model.clone());
    }
    assert_eq!(writer.finish().error, None);
    let reader = JournalReader::open(&directory.0).unwrap();
    for (tick, expected) in snapshots.iter().enumerate() {
        let state = reader
            .state_at(&chunk(), tick as u64)
            .unwrap()
            .unwrap_or_default();
        assert_eq!(&state, expected, "tick {tick}");
    }
    assert!(reader.warnings().is_empty());
}

fn sample_recording(directory: &Path) {
    let writer = start(directory, 1 << 22);
    let session = SubjectId::new(SubjectKind::Session, "session");
    let game = SubjectId::new(SubjectKind::Game, "game");
    let player = SubjectId::new(SubjectKind::Player, "player");
    writer.submit(
        session,
        JournalSource::Main,
        0,
        update(&[
            ("version", "0.1.0".into()),
            ("block_name.0", "core:air".into()),
            ("block_name.1", "core:stone".into()),
            ("block_name.2", "core:water".into()),
        ]),
    );
    let mut blocks = vec![0u8; 65536];
    let cell = |x: usize, y: usize, z: usize| (y | z << 5 | x << 10) * 2;
    blocks[cell(1, 12, 6)] = 1;
    let blocks_value = |blocks: &[u8]| {
        bytes_array(
            ElementKind::BlockId,
            ArrayLayout::ChunkVoxels,
            blocks.to_vec(),
        )
    };
    writer.submit(
        player.clone(),
        JournalSource::Main,
        1203,
        update(&[
            ("position", [97.5f32, -19.0, 230.5].into()),
            ("on_ground", true.into()),
        ]),
    );
    writer.submit(
        chunk(),
        JournalSource::VoxelWorker,
        1203,
        update(&[
            ("record.state", "Ready".into()),
            ("mirror.blocks", blocks_value(&blocks)),
        ]),
    );
    writer.submit(
        game,
        JournalSource::Main,
        1204,
        JournalChange::Event {
            name: "input.mouse_down".into(),
            fields: vec![("button".into(), "left".into())],
        },
    );
    blocks[cell(1, 12, 6)] = 0;
    writer.submit(
        chunk(),
        JournalSource::VoxelWorker,
        1204,
        update(&[("mirror.blocks", blocks_value(&blocks))]),
    );
    blocks[cell(1, 12, 6)] = 2;
    writer.submit(
        chunk(),
        JournalSource::FluidWorker,
        1205,
        update(&[("mirror.blocks", blocks_value(&blocks))]),
    );
    writer.submit(
        player.clone(),
        JournalSource::Main,
        1205,
        update(&[
            ("position", [97.5f32, -19.0, 230.25].into()),
            ("on_ground", true.into()),
        ]),
    );
    writer.submit(
        chunk(),
        JournalSource::VoxelWorker,
        1300,
        JournalChange::ClearFields {
            prefix: "mirror.".into(),
        },
    );
    writer.submit(player, JournalSource::Main, 1301, JournalChange::Removed);
    writer.finish();
}

fn render(write: impl FnOnce(&mut Vec<u8>) -> std::io::Result<()>) -> String {
    let mut output = Vec::new();
    write(&mut output).unwrap();
    String::from_utf8(output).unwrap()
}

#[test]
fn reports_describe_the_sample_recording() {
    let directory = TemporaryDirectory::new();
    sample_recording(&directory.0);
    let reader = JournalReader::open(&directory.0).unwrap();
    let filters = ReportFilters::default();

    let timeline = render(|output| write_timeline(&reader, &filters, output));
    println!("{timeline}");
    for expected in [
        "chunk/3_-1_7 [voxel_worker] record.state: Ready",
        "mirror.blocks: array novo [32768 células] core:air×32767, core:stone×1",
        "game/game [main] evento input.mouse_down: button=left",
        "mirror.blocks (97,-20,230): core:stone → core:air",
        "[fluid_worker] mirror.blocks (97,-20,230): core:air → core:water",
        "position: (97.5,-19.0,230.5) → (97.5,-19.0,230.25)",
        "campos removidos: mirror.blocks",
        "player/player [main] removido",
    ] {
        assert!(timeline.contains(expected), "{expected}");
    }

    let state = render(|output| write_state(&reader, 1204, &filters, output));
    println!("{state}");
    assert!(state.contains("== chunk/3_-1_7 (tick 1204)"));
    assert!(state.contains("  mirror.blocks: [32768 células] core:air×32768\n"));
    assert!(state.contains("  on_ground: true\n"));

    let list = render(|output| write_list(&reader, &filters, output));
    println!("{list}");
    assert!(list.contains("chunk/3_-1_7"));

    let text = render(|output| write_text(&reader, &filters, None, output));
    println!("{text}");
    assert!(text.contains("== player/player\ntick 1203 "));

    let output_directory = directory.0.join("texto");
    render(|output| write_text(&reader, &filters, Some(&output_directory), output));
    assert!(output_directory.join("chunks/3_-1_7.txt").is_file());
    assert!(output_directory.join("player.txt").is_file());

    let filtered = ReportFilters {
        subjects: vec!["chunk/".to_owned()],
        field: Some("mirror".to_owned()),
        from_tick: Some(1204),
        to_tick: Some(1204),
        max_cells: 0,
    };
    let timeline = render(|output| write_timeline(&reader, &filtered, output));
    assert_eq!(timeline.lines().count(), 1, "{timeline}");

    let limited = ReportFilters {
        subjects: vec!["chunk/".to_owned()],
        max_cells: 1,
        ..ReportFilters::default()
    };
    let state = render(|output| write_state(&reader, 1203, &limited, output));
    assert!(
        state.contains("core:air×32767, … mais 1 valores"),
        "{state}"
    );

    let single = JournalReader::open(directory.0.join("chunks/3_-1_7.vjl")).unwrap();
    assert_eq!(single.block_names()[&2], "core:water");
}
