use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use vox_save::{SaveDirectory, SavedMod, WorldManifest};

use crate::error::LauncherError;
use crate::files::io_error;
use crate::library::InstalledMod;
use crate::paths::LauncherPaths;
use crate::profile::{StoredProfile, is_single_directory_name, slug_from_name};

const FALLBACK_FOLDER: &str = "mundo";
const UNKNOWN_CHECKSUM: u32 = 0;

pub trait TrashBin {
    fn send(&self, path: &Path) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemTrash;

#[derive(Clone, Debug, PartialEq)]
pub struct StoredWorld {
    pub folder: String,
    pub manifest: WorldManifest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadableWorld {
    pub folder: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldLocation {
    slug: String,
    directory: PathBuf,
    custom: bool,
}

#[derive(Clone, Debug)]
pub struct WorldStore {
    location: WorldLocation,
    worlds: Vec<StoredWorld>,
    unreadable: Vec<UnreadableWorld>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModDifference {
    pub id: String,
    pub kind: ModDifferenceKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModDifferenceKind {
    Missing { saved_version: String },
    VersionChanged { saved: String, current: String },
    ContentChanged { version: String },
    Added { version: String },
}

#[cfg(any(windows, all(unix, not(target_os = "macos"))))]
impl TrashBin for SystemTrash {
    fn send(&self, path: &Path) -> Result<(), String> {
        trash::delete(path).map_err(|error| error.to_string())
    }
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
impl TrashBin for SystemTrash {
    fn send(&self, _path: &Path) -> Result<(), String> {
        Err("a Lixeira não está disponível neste sistema".to_string())
    }
}

impl StoredWorld {
    pub fn last_used_at(&self) -> u64 {
        self.manifest
            .last_saved_at
            .unwrap_or(self.manifest.created_at)
    }
}

impl WorldLocation {
    pub fn new(paths: &LauncherPaths, stored: &StoredProfile) -> Self {
        match &stored.profile.saves_directory {
            Some(directory) => Self {
                slug: stored.slug.clone(),
                directory: directory.clone(),
                custom: true,
            },
            None => Self::profile_default(paths, &stored.slug),
        }
    }

    pub fn profile_default(paths: &LauncherPaths, slug: &str) -> Self {
        Self {
            slug: slug.to_string(),
            directory: paths.profile_saves_directory(slug),
            custom: false,
        }
    }

    pub fn slug(&self) -> &str {
        &self.slug
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn is_custom(&self) -> bool {
        self.custom
    }

    pub fn is_missing(&self) -> bool {
        self.custom && !self.directory.is_dir()
    }

    pub fn world_directory(&self, world: &str) -> PathBuf {
        self.directory.join(world)
    }
}

impl WorldStore {
    pub fn load(location: &WorldLocation) -> Result<Self, LauncherError> {
        if !is_single_directory_name(&location.slug) {
            return Err(LauncherError::ProfileNotFound {
                slug: location.slug.clone(),
            });
        }
        let mut store = Self {
            location: location.clone(),
            worlds: Vec::new(),
            unreadable: Vec::new(),
        };
        for folder in world_folders(location)? {
            match SaveDirectory::read_manifest(&location.world_directory(&folder)) {
                Ok(manifest) => store.worlds.push(StoredWorld { folder, manifest }),
                Err(error) => store.unreadable.push(UnreadableWorld {
                    folder,
                    reason: error.to_string(),
                }),
            }
        }
        store.sort();
        store
            .unreadable
            .sort_by(|left, right| left.folder.cmp(&right.folder));
        Ok(store)
    }

    pub fn create(
        &mut self,
        name: &str,
        seed_text: &str,
        mods: &[InstalledMod],
    ) -> Result<String, LauncherError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(LauncherError::InvalidWorldName);
        }
        if self.location.is_missing() {
            return Err(LauncherError::SavesDirectoryMissing {
                path: self.location.directory.clone(),
            });
        }
        let saves = &self.location.directory;
        fs::create_dir_all(saves).map_err(io_error(saves))?;
        let base = slug_from_name(name, FALLBACK_FOLDER);
        let mut folder = base.clone();
        let mut number = 2u32;
        while self.location.world_directory(&folder).exists() {
            folder = format!("{base}-{number}");
            number += 1;
        }
        let mut manifest = WorldManifest::new(name, parse_seed(seed_text), unix_seconds());
        manifest.mods = saved_mods(mods);
        SaveDirectory::create(&self.location.world_directory(&folder), &manifest)?;
        self.worlds.push(StoredWorld {
            folder: folder.clone(),
            manifest,
        });
        self.sort();
        Ok(folder)
    }

    pub fn record_mods(&self, folder: &str, mods: &[InstalledMod]) -> Result<(), LauncherError> {
        if self.find(folder).is_none() {
            return Err(LauncherError::WorldNotFound {
                folder: folder.to_string(),
            });
        }
        let directory = self.location.world_directory(folder);
        SaveDirectory::record_mods(&directory, &saved_mods(mods))?;
        Ok(())
    }

    pub fn delete(&mut self, folder: &str, trash: &dyn TrashBin) -> Result<(), LauncherError> {
        let directory = self.location.world_directory(folder);
        if !is_single_directory_name(folder)
            || !directory.is_dir()
            || (self.location.custom && !is_world_directory(&directory))
        {
            return Err(LauncherError::WorldNotFound {
                folder: folder.to_string(),
            });
        }
        if SaveDirectory::is_locked(&directory) {
            let name = self
                .find(folder)
                .map_or(folder, |world| world.manifest.name.as_str());
            return Err(LauncherError::WorldInUse {
                name: name.to_string(),
            });
        }
        trash
            .send(&directory)
            .map_err(|reason| LauncherError::Trash {
                path: directory.clone(),
                reason,
            })?;
        self.worlds.retain(|world| world.folder != folder);
        self.unreadable.retain(|world| world.folder != folder);
        Ok(())
    }

    pub fn is_open(&self, folder: &str) -> bool {
        is_single_directory_name(folder)
            && SaveDirectory::is_locked(&self.location.world_directory(folder))
    }

    pub fn slug(&self) -> &str {
        &self.location.slug
    }

    pub fn worlds(&self) -> &[StoredWorld] {
        &self.worlds
    }

    pub fn unreadable(&self) -> &[UnreadableWorld] {
        &self.unreadable
    }

    pub fn len(&self) -> usize {
        self.worlds.len() + self.unreadable.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn find(&self, folder: &str) -> Option<&StoredWorld> {
        self.worlds.iter().find(|world| world.folder == folder)
    }

    fn sort(&mut self) {
        self.worlds.sort_by(|left, right| {
            right
                .last_used_at()
                .cmp(&left.last_used_at())
                .then_with(|| left.folder.cmp(&right.folder))
        });
    }
}

pub fn parse_seed(text: &str) -> u32 {
    let text = text.trim();
    if text.is_empty() {
        return random_seed();
    }
    text.parse()
        .unwrap_or_else(|_| crc32fast::hash(text.as_bytes()))
}

pub fn compare_mods(manifest: &WorldManifest, current: &[InstalledMod]) -> Vec<ModDifference> {
    let mut differences = Vec::new();
    for saved in &manifest.mods {
        let kind = match current
            .iter()
            .find(|installed| installed.key.id == saved.id)
        {
            None => ModDifferenceKind::Missing {
                saved_version: saved.version.clone(),
            },
            Some(installed) if installed.key.version != saved.version => {
                ModDifferenceKind::VersionChanged {
                    saved: saved.version.clone(),
                    current: installed.key.version.clone(),
                }
            }
            Some(installed)
                if saved.payload_crc32 != UNKNOWN_CHECKSUM
                    && installed.payload_checksum != saved.payload_crc32 =>
            {
                ModDifferenceKind::ContentChanged {
                    version: saved.version.clone(),
                }
            }
            Some(_) => continue,
        };
        differences.push(ModDifference {
            id: saved.id.clone(),
            kind,
        });
    }
    let added = current
        .iter()
        .filter(|installed| {
            manifest
                .mods
                .iter()
                .all(|saved| saved.id != installed.key.id)
        })
        .map(|installed| ModDifference {
            id: installed.key.id.clone(),
            kind: ModDifferenceKind::Added {
                version: installed.key.version.clone(),
            },
        });
    differences.extend(added);
    differences
}

pub(crate) fn open_world_name(
    paths: &LauncherPaths,
    slug: &str,
) -> Result<Option<String>, LauncherError> {
    let location = WorldLocation::profile_default(paths, slug);
    Ok(world_folders(&location)?.into_iter().find_map(|folder| {
        let directory = location.world_directory(&folder);
        SaveDirectory::is_locked(&directory).then(|| {
            SaveDirectory::read_manifest(&directory).map_or(folder, |manifest| manifest.name)
        })
    }))
}

pub(crate) fn is_world_directory(path: &Path) -> bool {
    SaveDirectory::manifest_paths(path)
        .iter()
        .any(|manifest| manifest.is_file())
}

pub(crate) fn world_folders(location: &WorldLocation) -> Result<Vec<String>, LauncherError> {
    let directory = &location.directory;
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(directory)(error)),
    };
    let mut folders = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_error(directory))?;
        if !entry.file_type().map_err(io_error(directory))?.is_dir() {
            continue;
        }
        if let Ok(folder) = entry.file_name().into_string()
            && is_single_directory_name(&folder)
            && (!location.custom || is_world_directory(&entry.path()))
        {
            folders.push(folder);
        }
    }
    Ok(folders)
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn saved_mods(mods: &[InstalledMod]) -> Vec<SavedMod> {
    mods.iter()
        .map(|installed| SavedMod {
            id: installed.key.id.clone(),
            version: installed.key.version.clone(),
            payload_crc32: installed.payload_checksum,
        })
        .collect()
}

fn random_seed() -> u32 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos()),
    );
    hasher.finish() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_support::{FakeTrash, TemporaryDirectory, install};
    use crate::library::ModLibrary;
    use crate::profile::ProfileStore;

    fn profiles(paths: &LauncherPaths) -> ProfileStore {
        let library = ModLibrary::scan(paths).expect("varrer");
        ProfileStore::load(paths, &library).expect("carregar")
    }

    fn location(paths: &LauncherPaths, slug: &str) -> WorldLocation {
        WorldLocation::profile_default(paths, slug)
    }

    fn installed(id: &str, version: &str, checksum: u32) -> InstalledMod {
        InstalledMod {
            key: crate::library::ModVersionKey {
                id: id.to_string(),
                version: version.to_string(),
            },
            name: id.to_string(),
            dependencies: Vec::new(),
            path: Default::default(),
            file_size: 0,
            payload_checksum: checksum,
        }
    }

    fn lock(directory: &Path) -> vox_save::OpenedWorld {
        SaveDirectory::open(directory).expect("abrir o mundo")
    }

    #[test]
    fn launcher_world_seed_from_number_text_or_random() {
        assert_eq!(parse_seed(" 48213 "), 48213);
        assert_eq!(parse_seed("4294967295"), u32::MAX);
        assert_eq!(parse_seed("ilha"), crc32fast::hash(b"ilha"));
        assert_eq!(parse_seed("123456789"), 123_456_789);
        assert_eq!(parse_seed("vox"), 0x13864396);
        assert_eq!(parse_seed("4294967296"), crc32fast::hash(b"4294967296"));
        assert_eq!(parse_seed("-5"), crc32fast::hash(b"-5"));
        let random: std::collections::HashSet<u32> = (0..8).map(|_| parse_seed("  ")).collect();
        assert!(random.len() > 1);
    }

    #[test]
    fn launcher_world_create_and_list_newest_first() {
        let directory = TemporaryDirectory::new("world-create");
        let paths = directory.paths();
        install(&paths, "core", "1.0.0", &[]);
        let mods = ModLibrary::scan(&paths).expect("varrer").mods;
        let mut store = WorldStore::load(&location(&paths, "teste")).expect("listar");
        assert!(store.is_empty());
        assert!(matches!(
            store.create("  ", "", &mods),
            Err(LauncherError::InvalidWorldName)
        ));
        assert_eq!(
            store.create("Minha Ilha", "7", &mods).expect("criar"),
            "minha-ilha"
        );
        assert_eq!(
            store.create("minha ilha", "", &mods).expect("criar"),
            "minha-ilha-2"
        );
        assert_eq!(store.create("../..", "", &mods).expect("criar"), "mundo");
        assert_eq!(store.create("CON", "", &mods).expect("criar"), "con-mundo");
        let manifest = &store.find("minha-ilha").expect("mundo").manifest;
        assert_eq!(manifest.seed, 7);
        assert_eq!(manifest.mods[0].payload_crc32, mods[0].payload_checksum);
        assert!(manifest.player.is_none() && manifest.simulation.is_none());
        let mut older = WorldManifest::new("Antigo", 1, 10);
        SaveDirectory::create(&location(&paths, "teste").world_directory("antigo"), &older)
            .expect("criar");
        older.name = "Jogado".to_string();
        older.last_saved_at = Some(u64::MAX);
        SaveDirectory::create(&location(&paths, "teste").world_directory("jogado"), &older)
            .expect("criar");
        let broken = location(&paths, "teste").world_directory("quebrado");
        fs::create_dir_all(&broken).expect("criar pasta");
        fs::write(broken.join("world.json"), "{").expect("gravar");
        let listed = WorldStore::load(&location(&paths, "teste")).expect("listar");
        assert_eq!(listed.worlds().first().expect("primeiro").folder, "jogado");
        assert_eq!(listed.worlds().last().expect("último").folder, "antigo");
        assert_eq!(listed.unreadable().len(), 1);
        assert_eq!(listed.unreadable()[0].folder, "quebrado");
        assert!(listed.unreadable()[0].reason.contains("manifesto"));
    }

    #[test]
    fn launcher_world_delete_goes_to_trash_and_never_erases_on_failure() {
        let directory = TemporaryDirectory::new("world-delete");
        let paths = directory.paths();
        let mut store = WorldStore::load(&location(&paths, "teste")).expect("listar");
        let folder = store.create("Ilha", "1", &[]).expect("criar");
        for invalid in ["..", ".", "", "a/b", "a\\b", "C:", "outro"] {
            assert!(
                matches!(
                    store.delete(invalid, &FakeTrash::new(&directory)),
                    Err(LauncherError::WorldNotFound { .. })
                ),
                "{invalid}"
            );
        }
        assert!(matches!(
            store.delete(&folder, &FakeTrash::failing(&directory)),
            Err(LauncherError::Trash { .. })
        ));
        assert!(
            location(&paths, "teste")
                .world_directory(&folder)
                .join("world.json")
                .is_file()
        );
        let opened = lock(&location(&paths, "teste").world_directory(&folder));
        assert!(store.is_open(&folder));
        assert!(matches!(
            store.delete(&folder, &FakeTrash::new(&directory)),
            Err(LauncherError::WorldInUse { .. })
        ));
        drop(opened);
        let trash = FakeTrash::new(&directory);
        store.delete(&folder, &trash).expect("apagar");
        assert!(trash.contains(&folder));
        assert!(!location(&paths, "teste").world_directory(&folder).exists());
        assert!(store.is_empty());
    }

    #[test]
    fn launcher_world_profile_delete_and_duplicate() {
        let directory = TemporaryDirectory::new("world-profile");
        let paths = directory.paths();
        let mut store = profiles(&paths);
        let slug = store.create(&paths, "Um").expect("criar");
        let mut worlds = WorldStore::load(&location(&paths, &slug)).expect("listar");
        let folder = worlds.create("Ilha", "", &[]).expect("criar mundo");
        let copy = store.duplicate(&paths, &slug, "Dois").expect("duplicar");
        assert!(!paths.profile_saves_directory(&copy).exists());
        let opened = lock(&location(&paths, &slug).world_directory(&folder));
        assert!(matches!(
            store.delete(&paths, &slug, &FakeTrash::new(&directory)),
            Err(LauncherError::WorldInUse { name }) if name == "Ilha"
        ));
        drop(opened);
        assert!(matches!(
            store.delete(&paths, &slug, &FakeTrash::failing(&directory)),
            Err(LauncherError::Trash { .. })
        ));
        assert!(store.find(&slug).is_some());
        assert!(location(&paths, &slug).world_directory(&folder).is_dir());
        let trash = FakeTrash::new(&directory);
        store.delete(&paths, &slug, &trash).expect("excluir");
        assert!(trash.contains(&slug));
        assert!(store.find(&slug).is_none());
    }

    #[test]
    fn launcher_world_unreadable_profile_can_be_deleted() {
        let directory = TemporaryDirectory::new("world-unreadable-profile");
        let paths = directory.paths();
        fs::create_dir_all(paths.profile_directory("ruim")).expect("criar pasta");
        fs::write(paths.profile_file("ruim"), "{").expect("gravar");
        let mut store = profiles(&paths);
        let trash = FakeTrash::new(&directory);
        store.delete(&paths, "ruim", &trash).expect("excluir");
        assert!(trash.contains("ruim"));
    }

    #[test]
    fn launcher_world_compare_mods_reports_each_difference() {
        let mut manifest = WorldManifest::new("Ilha", 1, 1);
        for (id, version, payload_crc32) in [
            ("core", "1.0.0", 1),
            ("maquinas", "1.0.0", 2),
            ("flores", "1.0.0", 3),
            ("ausente", "2.0.0", 4),
        ] {
            manifest.mods.push(SavedMod {
                id: id.to_string(),
                version: version.to_string(),
                payload_crc32,
            });
        }
        manifest.mods.push(SavedMod {
            id: "gravado-pelo-jogo".to_string(),
            version: "1.0.0".to_string(),
            payload_crc32: 0,
        });
        let current = [
            installed("gravado-pelo-jogo", "1.0.0", 7),
            installed("core", "1.0.0", 1),
            installed("maquinas", "1.1.0", 9),
            installed("flores", "1.0.0", 8),
            installed("novo", "0.1.0", 5),
        ];
        let kinds: Vec<(String, ModDifferenceKind)> = compare_mods(&manifest, &current)
            .into_iter()
            .map(|difference| (difference.id, difference.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                (
                    "maquinas".to_string(),
                    ModDifferenceKind::VersionChanged {
                        saved: "1.0.0".to_string(),
                        current: "1.1.0".to_string()
                    }
                ),
                (
                    "flores".to_string(),
                    ModDifferenceKind::ContentChanged {
                        version: "1.0.0".to_string()
                    }
                ),
                (
                    "ausente".to_string(),
                    ModDifferenceKind::Missing {
                        saved_version: "2.0.0".to_string()
                    }
                ),
                (
                    "novo".to_string(),
                    ModDifferenceKind::Added {
                        version: "0.1.0".to_string()
                    }
                ),
            ]
        );
    }

    #[test]
    fn launcher_world_custom_folder_ignores_common_folders() {
        let directory = TemporaryDirectory::new("world-custom");
        let paths = directory.paths();
        let chosen = directory.path().join("meus-mundos");
        let mut store = profiles(&paths);
        let slug = store.create(&paths, "Um").expect("criar");
        let mut stored = store.find(&slug).expect("perfil").clone();
        stored.profile.saves_directory = Some(chosen.clone());
        let custom = WorldLocation::new(&paths, &stored);
        assert!(custom.is_custom() && custom.is_missing());
        let mut worlds = WorldStore::load(&custom).expect("listar");
        assert!(matches!(
            worlds.create("Ilha", "", &[]),
            Err(LauncherError::SavesDirectoryMissing { .. })
        ));
        assert!(!chosen.exists());
        fs::create_dir_all(chosen.join("fotos")).expect("criar pasta");
        let folder = worlds.create("Fotos", "", &[]).expect("criar mundo");
        assert_eq!(folder, "fotos-2");
        let broken = chosen.join("antigo");
        fs::create_dir_all(&broken).expect("criar pasta");
        fs::write(broken.join("world.previous.json"), "{").expect("gravar");
        let mut listed = WorldStore::load(&custom).expect("listar");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed.unreadable()[0].folder, "antigo");
        assert!(matches!(
            listed.delete("fotos", &FakeTrash::new(&directory)),
            Err(LauncherError::WorldNotFound { .. })
        ));
        assert!(chosen.join("fotos").is_dir());
        store.save(&paths, &stored).expect("salvar");
        store
            .delete(&paths, &slug, &FakeTrash::new(&directory))
            .expect("excluir");
        assert!(chosen.join(&folder).is_dir());
    }
}
