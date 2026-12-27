use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::error::SaveError;
use crate::manifest::{MANIFEST_FORMAT_VERSION, RegionReference, SavedMod, WorldManifest};
use crate::region::RegionData;

const MANIFEST_FILE: &str = "world.json";
const PREVIOUS_MANIFEST_FILE: &str = "world.previous.json";
const LOCK_FILE: &str = "session.lock";
const REGIONS_DIRECTORY: &str = "regions";
const REGION_EXTENSION: &str = "vxr";
const TEMPORARY_EXTENSION: &str = "tmp";

#[derive(Debug)]
pub struct SaveDirectory;

#[derive(Debug)]
pub struct SaveSession {
    directory: PathBuf,
    committed_regions: BTreeMap<[i32; 3], RegionReference>,
    current_manifest_trusted: bool,
    _lock: File,
}

#[derive(Debug)]
pub struct OpenedWorld {
    pub session: SaveSession,
    pub manifest: WorldManifest,
    pub recovered: bool,
}

pub type RegionChanges = BTreeMap<[i32; 3], Option<Vec<u8>>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommitReport {
    pub bytes_written: u64,
    pub regions_written: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommitStep {
    RegionCreated,
    RegionWritten,
    RegionsSynced,
    BackupStaged,
    BackupReplaced,
    ManifestStaged,
    ManifestReplaced,
    Cleanup,
}

impl SaveDirectory {
    pub fn create(path: &Path, manifest: &WorldManifest) -> Result<(), SaveError> {
        let file = path.join(MANIFEST_FILE);
        if file.try_exists().map_err(io_error(&file))? {
            return Err(SaveError::WorldExists {
                path: path.to_path_buf(),
            });
        }
        let regions = path.join(REGIONS_DIRECTORY);
        fs::create_dir_all(&regions).map_err(io_error(&regions))?;
        let mut manifest = manifest.clone();
        manifest.format_version = MANIFEST_FORMAT_VERSION;
        manifest.regions.clear();
        let bytes = manifest_bytes(&file, &manifest)?;
        let temporary = temporary_path(&file);
        write_synced(&temporary, &bytes)?;
        fs::rename(&temporary, &file).map_err(io_error(&file))?;
        sync_directory(path)?;
        match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => sync_directory(parent),
            _ => Ok(()),
        }
    }

    pub fn manifest_paths(path: &Path) -> [PathBuf; 2] {
        [path.join(PREVIOUS_MANIFEST_FILE), path.join(MANIFEST_FILE)]
    }

    pub fn read_manifest(path: &Path) -> Result<WorldManifest, SaveError> {
        match read_manifest_file(&path.join(MANIFEST_FILE)) {
            Err(error) if !allows_recovery(&error) => Err(error),
            Err(error) => read_manifest_file(&path.join(PREVIOUS_MANIFEST_FILE)).map_err(|_| error),
            current => current,
        }
    }

    pub fn is_locked(path: &Path) -> bool {
        match File::open(path.join(LOCK_FILE)) {
            Ok(file) => file.try_lock_shared().is_err(),
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        }
    }

    pub fn record_mods(path: &Path, mods: &[SavedMod]) -> Result<(), SaveError> {
        let _lock = acquire_lock(path)?;
        let file = path.join(MANIFEST_FILE);
        let mut manifest = match read_manifest_file(&file) {
            Ok(manifest) => manifest,
            Err(error) if allows_recovery(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        if manifest.mods == mods {
            return Ok(());
        }
        manifest.mods = mods.to_vec();
        let bytes = manifest_bytes(&file, &manifest)?;
        let temporary = temporary_path(&file);
        write_synced(&temporary, &bytes)?;
        fs::rename(&temporary, &file).map_err(io_error(&file))?;
        sync_directory(path)
    }

    pub fn open(path: &Path) -> Result<OpenedWorld, SaveError> {
        let lock = acquire_lock(path)?;
        let (manifest, recovered) = match load_checked(path, MANIFEST_FILE) {
            Ok(manifest) => (manifest, false),
            Err(error) if !allows_recovery(&error) => return Err(error),
            Err(error) => match load_checked(path, PREVIOUS_MANIFEST_FILE) {
                Ok(manifest) => (manifest, true),
                Err(_) => return Err(error),
            },
        };
        let session = SaveSession {
            directory: path.to_path_buf(),
            committed_regions: references_by_coordinate(&manifest.regions),
            current_manifest_trusted: !recovered,
            _lock: lock,
        };
        Ok(OpenedWorld {
            session,
            manifest,
            recovered,
        })
    }

    pub fn read_region(path: &Path, reference: &RegionReference) -> Result<RegionData, SaveError> {
        let file = path.join(REGIONS_DIRECTORY).join(&reference.file);
        let bytes = fs::read(&file).map_err(io_error(&file))?;
        if crc32fast::hash(&bytes) != reference.crc32 {
            return Err(SaveError::RegionChecksumMismatch { path: file });
        }
        RegionData::decode(&bytes)
    }
}

impl SaveSession {
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn regions(&self) -> &BTreeMap<[i32; 3], RegionReference> {
        &self.committed_regions
    }

    pub fn commit(
        &mut self,
        mut manifest: WorldManifest,
        changes: &RegionChanges,
    ) -> Result<CommitReport, SaveError> {
        let regions_directory = self.directory.join(REGIONS_DIRECTORY);
        fs::create_dir_all(&regions_directory).map_err(io_error(&regions_directory))?;
        sync_directory(&self.directory)?;

        let mut report = CommitReport::default();
        let revisions = latest_revisions(&regions_directory)?;
        let mut references = self.committed_regions.clone();
        for (coordinate, change) in changes {
            let Some(bytes) = change else {
                references.remove(coordinate);
                continue;
            };
            let crc32 = crc32fast::hash(bytes);
            if let Some(reference) = self.committed_regions.get(coordinate)
                && reference.crc32 == crc32
                && fs::read(regions_directory.join(&reference.file))
                    .is_ok_and(|existing| existing == *bytes)
            {
                continue;
            }
            let revision = revisions.get(coordinate).map_or(1, |latest| latest + 1);
            let [x, y, z] = *coordinate;
            let file = format!("{x}.{y}.{z}.{revision}.{REGION_EXTENSION}");
            write_region(&regions_directory.join(&file), bytes)?;
            report.bytes_written += bytes.len() as u64;
            report.regions_written += 1;
            references.insert(
                *coordinate,
                RegionReference {
                    coordinate: *coordinate,
                    file,
                    crc32,
                },
            );
        }
        sync_directory(&regions_directory)?;
        interruption_point(CommitStep::RegionsSynced)?;

        manifest.format_version = MANIFEST_FORMAT_VERSION;
        manifest.regions = references.values().cloned().collect();
        let file = self.directory.join(MANIFEST_FILE);
        let bytes = manifest_bytes(&file, &manifest)?;
        if self.current_manifest_trusted {
            self.back_up_current_manifest()?;
        }
        let temporary = temporary_path(&file);
        write_synced(&temporary, &bytes)?;
        interruption_point(CommitStep::ManifestStaged)?;
        fs::rename(&temporary, &file).map_err(io_error(&file))?;
        self.current_manifest_trusted = true;
        self.committed_regions = references;
        interruption_point(CommitStep::ManifestReplaced)?;
        sync_directory(&self.directory)?;
        report.bytes_written += bytes.len() as u64;

        if interruption_point(CommitStep::Cleanup).is_ok() {
            self.remove_leftovers(&manifest);
        }
        Ok(report)
    }

    fn back_up_current_manifest(&self) -> Result<(), SaveError> {
        let current = self.directory.join(MANIFEST_FILE);
        let bytes = match fs::read(&current) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(io_error(&current)(error)),
        };
        if parse_manifest(&current, &bytes).is_err() {
            return Ok(());
        }
        let previous = self.directory.join(PREVIOUS_MANIFEST_FILE);
        let temporary = temporary_path(&previous);
        write_synced(&temporary, &bytes)?;
        interruption_point(CommitStep::BackupStaged)?;
        fs::rename(&temporary, &previous).map_err(io_error(&previous))?;
        sync_directory(&self.directory)?;
        interruption_point(CommitStep::BackupReplaced)
    }

    fn remove_leftovers(&self, manifest: &WorldManifest) {
        remove_matching(&self.directory, |name| {
            has_extension(name, TEMPORARY_EXTENSION)
        });
        let previous = match read_manifest_file(&self.directory.join(PREVIOUS_MANIFEST_FILE)) {
            Ok(previous) => previous.regions,
            Err(SaveError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Vec::new()
            }
            Err(_) => return,
        };
        let referenced: HashSet<&str> = manifest
            .regions
            .iter()
            .chain(&previous)
            .map(|reference| reference.file.as_str())
            .collect();
        remove_matching(&self.directory.join(REGIONS_DIRECTORY), |name| {
            has_extension(name, TEMPORARY_EXTENSION)
                || (parse_region_file_name(name).is_some() && !referenced.contains(name))
        });
    }
}

fn acquire_lock(directory: &Path) -> Result<File, SaveError> {
    let path = directory.join(LOCK_FILE);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(io_error(&path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(SaveError::WorldInUse {
            path: directory.to_path_buf(),
        }),
        Err(TryLockError::Error(error)) => Err(io_error(&path)(error)),
    }
}

fn load_checked(directory: &Path, manifest_file: &str) -> Result<WorldManifest, SaveError> {
    let manifest = read_manifest_file(&directory.join(manifest_file))?;
    let block_count = manifest.palettes.blocks.names().len();
    for reference in &manifest.regions {
        let region = SaveDirectory::read_region(directory, reference)?;
        if let Some(edit) = region
            .voxel_edits
            .values()
            .flatten()
            .find(|edit| edit.block as usize >= block_count)
        {
            return Err(SaveError::BlockOutsidePalette { index: edit.block });
        }
    }
    Ok(manifest)
}

fn read_manifest_file(path: &Path) -> Result<WorldManifest, SaveError> {
    let bytes = fs::read(path).map_err(io_error(path))?;
    parse_manifest(path, &bytes)
}

fn parse_manifest(path: &Path, bytes: &[u8]) -> Result<WorldManifest, SaveError> {
    let json_error = |source| SaveError::Json {
        path: path.to_path_buf(),
        source,
    };
    let invalid = |reason: String| SaveError::InvalidManifest {
        path: path.to_path_buf(),
        reason,
    };
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(json_error)?;
    let version = value
        .get("format_version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| invalid("'format_version' ausente ou inválido".to_string()))?;
    if version > u64::from(MANIFEST_FORMAT_VERSION) {
        return Err(SaveError::UnsupportedManifestVersion { version });
    }
    if version != u64::from(MANIFEST_FORMAT_VERSION) {
        return Err(invalid(format!("'format_version' {version} inexistente")));
    }
    let manifest: WorldManifest = serde_json::from_value(value).map_err(json_error)?;
    let mut coordinates = HashSet::new();
    for reference in &manifest.regions {
        if !is_plain_file_name(&reference.file) {
            return Err(invalid(format!(
                "nome de região inválido: '{}'",
                reference.file
            )));
        }
        if !coordinates.insert(reference.coordinate) {
            return Err(invalid("região repetida".to_string()));
        }
    }
    Ok(manifest)
}

fn manifest_bytes(path: &Path, manifest: &WorldManifest) -> Result<Vec<u8>, SaveError> {
    serde_json::to_vec_pretty(manifest).map_err(|source| SaveError::Json {
        path: path.to_path_buf(),
        source,
    })
}

fn references_by_coordinate(references: &[RegionReference]) -> BTreeMap<[i32; 3], RegionReference> {
    references
        .iter()
        .map(|reference| (reference.coordinate, reference.clone()))
        .collect()
}

fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && !name.contains(['/', '\\', ':', '\0'])
        && !name.contains("..")
}

fn parse_region_file_name(name: &str) -> Option<([i32; 3], u64)> {
    let mut parts = name.split('.');
    let coordinate = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    let revision = parts.next()?.parse().ok()?;
    (parts.next() == Some(REGION_EXTENSION) && parts.next().is_none())
        .then_some((coordinate, revision))
}

fn latest_revisions(directory: &Path) -> Result<BTreeMap<[i32; 3], u64>, SaveError> {
    let mut revisions = BTreeMap::new();
    for entry in fs::read_dir(directory).map_err(io_error(directory))? {
        let name = entry.map_err(io_error(directory))?.file_name();
        if let Some((coordinate, revision)) = name.to_str().and_then(parse_region_file_name) {
            let latest = revisions.entry(coordinate).or_insert(revision);
            *latest = revision.max(*latest);
        }
    }
    Ok(revisions)
}

fn write_region(path: &Path, bytes: &[u8]) -> Result<(), SaveError> {
    let mut file = File::create_new(path).map_err(io_error(path))?;
    let (first_half, second_half) = bytes.split_at(bytes.len() / 2);
    file.write_all(first_half).map_err(io_error(path))?;
    interruption_point(CommitStep::RegionCreated)?;
    file.write_all(second_half)
        .and_then(|()| file.sync_all())
        .map_err(io_error(path))?;
    interruption_point(CommitStep::RegionWritten)
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), SaveError> {
    File::create(path)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .map_err(io_error(path))
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(TEMPORARY_EXTENSION);
    PathBuf::from(name)
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> Result<(), SaveError> {
    File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(io_error(path))
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> Result<(), SaveError> {
    Ok(())
}

fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|found| found == extension)
}

fn remove_matching(directory: &Path, matches: impl Fn(&str) -> bool) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_str().is_some_and(&matches) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> SaveError {
    let path = path.to_path_buf();
    move |source| SaveError::Io { path, source }
}

#[cfg(not(test))]
fn interruption_point(_step: CommitStep) -> Result<(), SaveError> {
    Ok(())
}

#[cfg(test)]
fn interruption_point(step: CommitStep) -> Result<(), SaveError> {
    if tests::INTERRUPT_AT.get() == Some(step) {
        return Err(SaveError::Io {
            path: PathBuf::new(),
            source: io::Error::other("interrupção simulada"),
        });
    }
    Ok(())
}

fn allows_recovery(error: &SaveError) -> bool {
    match error {
        SaveError::UnsupportedManifestVersion { .. }
        | SaveError::UnsupportedRegionVersion { .. } => false,
        SaveError::Io { source, .. } => source.kind() == io::ErrorKind::NotFound,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::region::tests::sample_region;

    thread_local! {
        pub(super) static INTERRUPT_AT: Cell<Option<CommitStep>> = const { Cell::new(None) };
    }

    struct TemporaryWorld(PathBuf);

    impl TemporaryWorld {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "vox-save-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            SaveDirectory::create(&path, &WorldManifest::new("Teste", 7, 100)).unwrap();
            Self(path)
        }

        fn region_files(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(self.0.join(REGIONS_DIRECTORY))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn current_region_path(&self) -> PathBuf {
            let manifest = read_manifest_file(&self.0.join(MANIFEST_FILE)).unwrap();
            self.0
                .join(REGIONS_DIRECTORY)
                .join(&manifest.regions[0].file)
        }
    }

    impl Drop for TemporaryWorld {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn regions(block: u32) -> BTreeMap<[i32; 3], RegionData> {
        BTreeMap::from([
            ([0, 0, 0], sample_region(block)),
            ([-1, 0, -2], sample_region(block + 100)),
        ])
    }

    fn changes(regions: &BTreeMap<[i32; 3], RegionData>) -> RegionChanges {
        regions
            .iter()
            .map(|(&coordinate, region)| {
                let bytes = (!region.is_empty()).then(|| region.encode().unwrap());
                (coordinate, bytes)
            })
            .collect()
    }

    fn stored_regions(path: &Path, world: &OpenedWorld) -> BTreeMap<[i32; 3], RegionData> {
        world
            .session
            .regions()
            .iter()
            .map(|(&coordinate, reference)| {
                let region = SaveDirectory::read_region(path, reference).unwrap();
                (coordinate, region)
            })
            .collect()
    }

    fn manifest_with_blocks(block: u32) -> WorldManifest {
        let mut manifest = WorldManifest::new("Teste", 7, 100);
        for index in 0..=block + 100 {
            manifest
                .palettes
                .blocks
                .index_of_or_insert(&format!("core:{index}"));
        }
        manifest
    }

    fn commit(world: &mut OpenedWorld, block: u32) -> Result<CommitReport, SaveError> {
        let mut manifest = manifest_with_blocks(block);
        manifest.played_seconds = u64::from(block);
        world.session.commit(manifest, &changes(&regions(block)))
    }

    fn save(path: &Path, block: u32) -> CommitReport {
        let mut world = SaveDirectory::open(path).unwrap();
        commit(&mut world, block).unwrap()
    }

    fn assert_generation(path: &Path, block: u32, recovered: bool) {
        let world = SaveDirectory::open(path).unwrap();
        assert_eq!(world.manifest.played_seconds, u64::from(block));
        assert_eq!(stored_regions(path, &world), regions(block));
        assert_eq!(world.recovered, recovered);
    }

    #[test]
    fn save_commit_new_world_opens_empty() {
        let world = TemporaryWorld::new();
        let opened = SaveDirectory::open(&world.0).unwrap();
        assert_eq!(opened.manifest, WorldManifest::new("Teste", 7, 100));
        assert!(opened.session.regions().is_empty());
        assert!(!opened.recovered);
        assert!(matches!(
            SaveDirectory::create(&world.0, &opened.manifest),
            Err(SaveError::WorldExists { .. })
        ));
    }

    #[test]
    fn save_commit_second_open_is_refused() {
        let world = TemporaryWorld::new();
        assert!(!SaveDirectory::is_locked(&world.0));
        let opened = SaveDirectory::open(&world.0).unwrap();
        assert!(SaveDirectory::is_locked(&world.0));
        assert!(matches!(
            SaveDirectory::open(&world.0),
            Err(SaveError::WorldInUse { .. })
        ));
        assert!(SaveDirectory::read_manifest(&world.0).is_ok());
        drop(opened);
        assert!(!SaveDirectory::is_locked(&world.0));
        assert!(SaveDirectory::open(&world.0).is_ok());
    }

    #[test]
    fn save_commit_round_trip_with_negative_region() {
        let world = TemporaryWorld::new();
        let report = save(&world.0, 1);
        assert_eq!(report.regions_written, 2);
        assert!(report.bytes_written > 0);
        assert!(world.region_files().contains(&"-1.0.-2.1.vxr".to_string()));
        assert_generation(&world.0, 1, false);
    }

    #[test]
    fn save_commit_reuses_unchanged_regions_and_drops_empty_ones() {
        let world = TemporaryWorld::new();
        let mut opened = SaveDirectory::open(&world.0).unwrap();
        commit(&mut opened, 1).unwrap();
        assert_eq!(commit(&mut opened, 1).unwrap().regions_written, 0);
        let mut changed = regions(1);
        changed.insert([0, 0, 0], sample_region(9));
        changed.insert([-1, 0, -2], RegionData::default());
        let report = opened
            .session
            .commit(manifest_with_blocks(9), &changes(&changed))
            .unwrap();
        assert_eq!(report.regions_written, 1);
        let manifest = SaveDirectory::read_manifest(&world.0).unwrap();
        assert_eq!(manifest.regions.len(), 1);
        assert_eq!(manifest.regions[0].file, "0.0.0.2.vxr");
    }

    #[test]
    fn save_commit_keeps_regions_that_are_not_mentioned() {
        let world = TemporaryWorld::new();
        save(&world.0, 1);
        for block in 2..5 {
            let mut opened = SaveDirectory::open(&world.0).unwrap();
            let changed = BTreeMap::from([([0, 0, 0], sample_region(block))]);
            let report = opened
                .session
                .commit(manifest_with_blocks(block), &changes(&changed))
                .unwrap();
            assert_eq!(report.regions_written, 1);
        }
        let opened = SaveDirectory::open(&world.0).unwrap();
        let mut expected = regions(1);
        expected.insert([0, 0, 0], sample_region(4));
        assert_eq!(stored_regions(&world.0, &opened), expected);
        assert!(!opened.recovered);
    }

    #[test]
    fn save_format_block_outside_the_palette_recovers_previous() {
        let world = TemporaryWorld::new();
        save(&world.0, 1);
        let mut opened = SaveDirectory::open(&world.0).unwrap();
        opened
            .session
            .commit(manifest_with_blocks(1), &changes(&regions(900)))
            .unwrap();
        drop(opened);
        assert_generation(&world.0, 1, true);
        fs::remove_file(world.0.join(PREVIOUS_MANIFEST_FILE)).unwrap();
        assert!(matches!(
            SaveDirectory::open(&world.0),
            Err(SaveError::BlockOutsidePalette { index: 1000 })
        ));
    }

    #[test]
    fn save_commit_removes_unreferenced_files() {
        let world = TemporaryWorld::new();
        fs::write(
            world.0.join(REGIONS_DIRECTORY).join("0.0.0.50.vxr"),
            "resto",
        )
        .unwrap();
        fs::write(world.0.join("world.json.tmp"), "resto").unwrap();
        save(&world.0, 1);
        save(&world.0, 2);
        save(&world.0, 3);
        assert_eq!(
            world.region_files(),
            [
                "-1.0.-2.2.vxr",
                "-1.0.-2.3.vxr",
                "0.0.0.52.vxr",
                "0.0.0.53.vxr"
            ]
        );
        assert!(!world.0.join("world.json.tmp").exists());
    }

    #[test]
    fn save_commit_interrupted_at_every_step_keeps_a_coherent_world() {
        let steps = [
            (CommitStep::RegionCreated, 2),
            (CommitStep::RegionWritten, 2),
            (CommitStep::RegionsSynced, 2),
            (CommitStep::BackupStaged, 2),
            (CommitStep::BackupReplaced, 2),
            (CommitStep::ManifestStaged, 2),
            (CommitStep::ManifestReplaced, 3),
            (CommitStep::Cleanup, 3),
        ];
        for (step, expected) in steps {
            let world = TemporaryWorld::new();
            save(&world.0, 1);
            save(&world.0, 2);
            let mut opened = SaveDirectory::open(&world.0).unwrap();
            INTERRUPT_AT.set(Some(step));
            let result = commit(&mut opened, 3);
            INTERRUPT_AT.set(None);
            assert_eq!(result.is_ok(), step == CommitStep::Cleanup, "{step:?}");
            assert!(world.0.join(MANIFEST_FILE).exists(), "{step:?}");
            drop(opened);
            assert_generation(&world.0, expected, false);
            save(&world.0, 4);
            assert_generation(&world.0, 4, false);
        }
    }

    #[test]
    fn save_commit_corrupt_manifest_recovers_previous() {
        let world = TemporaryWorld::new();
        save(&world.0, 1);
        save(&world.0, 2);
        fs::write(world.0.join(MANIFEST_FILE), "{").unwrap();
        assert_eq!(
            SaveDirectory::read_manifest(&world.0)
                .unwrap()
                .played_seconds,
            1
        );
        assert_generation(&world.0, 1, true);
        fs::remove_file(world.0.join(MANIFEST_FILE)).unwrap();
        assert_generation(&world.0, 1, true);
    }

    #[test]
    fn save_commit_corrupt_region_recovers_previous() {
        let world = TemporaryWorld::new();
        save(&world.0, 1);
        save(&world.0, 2);
        fs::write(world.current_region_path(), "lixo").unwrap();
        assert_generation(&world.0, 1, true);
    }

    #[test]
    fn save_commit_after_recovery_keeps_the_good_previous() {
        let world = TemporaryWorld::new();
        save(&world.0, 1);
        save(&world.0, 2);
        fs::write(world.current_region_path(), "lixo").unwrap();
        save(&world.0, 3);
        assert_generation(&world.0, 3, false);
        fs::write(world.current_region_path(), "lixo").unwrap();
        assert_generation(&world.0, 1, true);
    }

    #[test]
    fn save_commit_both_generations_broken_changes_nothing() {
        let world = TemporaryWorld::new();
        save(&world.0, 1);
        fs::write(world.0.join(MANIFEST_FILE), "{").unwrap();
        fs::write(world.0.join(PREVIOUS_MANIFEST_FILE), "[").unwrap();
        let files = world.region_files();
        assert!(matches!(
            SaveDirectory::open(&world.0),
            Err(SaveError::Json { .. })
        ));
        assert_eq!(fs::read(world.0.join(MANIFEST_FILE)).unwrap(), b"{");
        assert_eq!(world.region_files(), files);
    }

    #[test]
    fn save_format_future_manifest_is_refused_untouched() {
        let world = TemporaryWorld::new();
        save(&world.0, 1);
        let future = br#"{"format_version":2,"novo":true}"#;
        fs::write(world.0.join(MANIFEST_FILE), future).unwrap();
        let previous = fs::read(world.0.join(PREVIOUS_MANIFEST_FILE)).unwrap();
        let files = world.region_files();
        assert!(matches!(
            SaveDirectory::open(&world.0),
            Err(SaveError::UnsupportedManifestVersion { version: 2 })
        ));
        assert!(matches!(
            SaveDirectory::read_manifest(&world.0),
            Err(SaveError::UnsupportedManifestVersion { version: 2 })
        ));
        assert_eq!(fs::read(world.0.join(MANIFEST_FILE)).unwrap(), future);
        assert_eq!(
            fs::read(world.0.join(PREVIOUS_MANIFEST_FILE)).unwrap(),
            previous
        );
        assert_eq!(world.region_files(), files);
    }

    #[test]
    fn save_format_region_file_outside_regions_is_refused() {
        let world = TemporaryWorld::new();
        for name in ["../world.json", "a/b.vxr", "a\\b.vxr", "..", "C:x", ""] {
            let mut manifest = WorldManifest::new("Teste", 7, 100);
            manifest.regions.push(RegionReference {
                coordinate: [0, 0, 0],
                file: name.to_string(),
                crc32: 0,
            });
            fs::write(
                world.0.join(MANIFEST_FILE),
                serde_json::to_vec(&manifest).unwrap(),
            )
            .unwrap();
            assert!(
                matches!(
                    SaveDirectory::open(&world.0),
                    Err(SaveError::InvalidManifest { .. })
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn save_format_future_region_version_does_not_fall_back() {
        assert!(!allows_recovery(&SaveError::UnsupportedRegionVersion {
            version: 2
        }));
        let failure = |kind| SaveError::Io {
            path: PathBuf::new(),
            source: io::Error::from(kind),
        };
        assert!(!allows_recovery(&failure(io::ErrorKind::PermissionDenied)));
        assert!(allows_recovery(&failure(io::ErrorKind::NotFound)));
    }

    #[test]
    fn save_format_record_mods_changes_only_the_mod_list() {
        let world = TemporaryWorld::new();
        let before = SaveDirectory::read_manifest(&world.0).unwrap();
        let mods = vec![SavedMod {
            id: "core".to_string(),
            version: "1.0.0".to_string(),
            payload_crc32: 9,
        }];
        SaveDirectory::record_mods(&world.0, &mods).unwrap();
        let after = SaveDirectory::read_manifest(&world.0).unwrap();
        assert_eq!(after, WorldManifest { mods, ..before });

        let opened = SaveDirectory::open(&world.0).unwrap();
        assert!(matches!(
            SaveDirectory::record_mods(&world.0, &[]),
            Err(SaveError::WorldInUse { .. })
        ));
        drop(opened);
    }
}
