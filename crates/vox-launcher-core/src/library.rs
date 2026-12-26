use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use vox_vpack::vmod::{VmodArchive, VmodEntryKind, is_valid_mod_id, vmod_decode};

use crate::error::LauncherError;
use crate::files::{io_error, write_atomic};
use crate::paths::LauncherPaths;

const PAYLOAD_CHECKSUM_OFFSET: usize = 12;
const MAXIMUM_VERSION_FILE_NAME_LENGTH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ModVersionKey {
    pub id: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledMod {
    pub key: ModVersionKey,
    pub name: String,
    pub dependencies: Vec<String>,
    pub path: PathBuf,
    pub file_size: u64,
    pub payload_checksum: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadableMod {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct ModLibrary {
    pub mods: Vec<InstalledMod>,
    pub unreadable: Vec<UnreadableMod>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportOutcome {
    Installed(ModVersionKey),
    AlreadyInstalled(ModVersionKey),
    NeedsConfirmation {
        key: ModVersionKey,
        existing_path: PathBuf,
    },
}

pub(crate) struct ModFile {
    pub(crate) archive: VmodArchive,
    pub(crate) manifest: ModManifest,
    pub(crate) manifest_text: String,
    pub(crate) bytes: Vec<u8>,
}

impl Ord for ModVersionKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.id
            .cmp(&other.id)
            .then_with(|| compare_versions(&self.version, &other.version))
    }
}

impl PartialOrd for ModVersionKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl ModLibrary {
    pub fn scan(paths: &LauncherPaths) -> Result<Self, LauncherError> {
        let directory = paths.mods_directory();
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(io_error(&directory)(error)),
        };
        let mut files = Vec::new();
        for entry in entries {
            let path = entry.map_err(io_error(&directory))?.path();
            let is_mod = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("vmod"));
            if is_mod && path.is_file() {
                files.push(path);
            }
        }
        files.sort();

        let mut library = Self::default();
        let mut candidates = Vec::new();
        for path in files {
            match read_mod_file(&path) {
                Ok(file) => {
                    let modified = fs::metadata(&path)
                        .and_then(|metadata| metadata.modified())
                        .unwrap_or(SystemTime::UNIX_EPOCH);
                    candidates.push((installed_mod(path, &file), modified));
                }
                Err(reason) => library.unreadable.push(UnreadableMod { path, reason }),
            }
        }
        candidates.sort_by(|(left, left_modified), (right, right_modified)| {
            left.key
                .cmp(&right.key)
                .then_with(|| right_modified.cmp(left_modified))
        });
        for (candidate, _) in candidates {
            match library.mods.last() {
                Some(kept) if kept.key == candidate.key => {
                    let reason = format!(
                        "{} {} repetido; o launcher usa '{}', modificado por último",
                        candidate.key.id,
                        candidate.key.version,
                        kept.path.display()
                    );
                    library.unreadable.push(UnreadableMod {
                        path: candidate.path,
                        reason,
                    });
                }
                _ => library.mods.push(candidate),
            }
        }
        Ok(library)
    }

    pub fn find(&self, id: &str, version: &str) -> Option<&InstalledMod> {
        self.mods
            .iter()
            .find(|installed| installed.key.id == id && installed.key.version == version)
    }

    pub fn versions(&self, id: &str) -> Vec<&InstalledMod> {
        self.mods
            .iter()
            .rev()
            .filter(|installed| installed.key.id == id)
            .collect()
    }

    pub fn latest(&self, id: &str) -> Option<&InstalledMod> {
        self.mods
            .iter()
            .rev()
            .find(|installed| installed.key.id == id)
    }

    pub fn identifiers(&self) -> Vec<&str> {
        let mut identifiers: Vec<&str> = self
            .mods
            .iter()
            .map(|installed| installed.key.id.as_str())
            .collect();
        identifiers.dedup();
        identifiers
    }
}

pub fn compare_versions(left: &str, right: &str) -> Ordering {
    left.split('.')
        .map(version_part)
        .cmp(right.split('.').map(version_part))
        .then_with(|| left.cmp(right))
}

pub fn import_mod(
    paths: &LauncherPaths,
    source: &Path,
    replace_existing: bool,
) -> Result<ImportOutcome, LauncherError> {
    let file = read_mod_file(source).map_err(|reason| LauncherError::InvalidMod {
        path: source.to_path_buf(),
        reason,
    })?;
    let key = ModVersionKey {
        id: file.archive.mod_id.clone(),
        version: file.archive.mod_version.clone(),
    };
    let library = ModLibrary::scan(paths)?;
    let destination = match library.find(&key.id, &key.version) {
        Some(installed) => installed.path.clone(),
        None => paths.mods_directory().join(format!(
            "{}-{}.vmod",
            key.id,
            sanitized_version(&key.version)
        )),
    };
    if destination.exists() {
        let existing = fs::read(&destination).map_err(io_error(&destination))?;
        if existing == file.bytes {
            return Ok(ImportOutcome::AlreadyInstalled(key));
        }
        if !replace_existing {
            return Ok(ImportOutcome::NeedsConfirmation {
                key,
                existing_path: destination,
            });
        }
    }
    write_atomic(&destination, &file.bytes)?;
    Ok(ImportOutcome::Installed(key))
}

pub fn remove_mod(installed: &InstalledMod) -> Result<(), LauncherError> {
    fs::remove_file(&installed.path).map_err(io_error(&installed.path))
}

pub(crate) fn read_mod_file(path: &Path) -> Result<ModFile, String> {
    let bytes = fs::read(path).map_err(|error| format!("não foi possível ler: {error}"))?;
    let archive = vmod_decode(&bytes).map_err(|error| error.to_string())?;
    if !is_valid_mod_id(&archive.mod_id) {
        return Err(format!("id de mod inválido: '{}'", archive.mod_id));
    }
    let manifest_entry = archive
        .entries
        .iter()
        .find(|entry| entry.kind == VmodEntryKind::Manifest)
        .ok_or_else(|| "o arquivo não tem mod.json".to_string())?;
    let manifest_text = String::from_utf8(manifest_entry.data.clone())
        .map_err(|_| "mod.json não está em UTF-8".to_string())?;
    let manifest = serde_json::from_str(manifest_text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("mod.json inválido: {error}"))?;
    Ok(ModFile {
        archive,
        manifest,
        manifest_text,
        bytes,
    })
}

fn installed_mod(path: PathBuf, file: &ModFile) -> InstalledMod {
    let mut checksum = [0u8; 4];
    checksum.copy_from_slice(&file.bytes[PAYLOAD_CHECKSUM_OFFSET..PAYLOAD_CHECKSUM_OFFSET + 4]);
    InstalledMod {
        key: ModVersionKey {
            id: file.archive.mod_id.clone(),
            version: file.archive.mod_version.clone(),
        },
        name: file.manifest.name.clone(),
        dependencies: file.manifest.dependencies.clone(),
        path,
        file_size: file.bytes.len() as u64,
        payload_checksum: u32::from_le_bytes(checksum),
    }
}

fn version_part(part: &str) -> (Option<u64>, &str) {
    match part.parse::<u64>() {
        Ok(number) => (Some(number), ""),
        Err(_) => (None, part),
    }
}

fn sanitized_version(version: &str) -> String {
    let sanitized: String = version
        .chars()
        .take(MAXIMUM_VERSION_FILE_NAME_LENGTH)
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_' | '+') {
                character
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "0".to_string()
    } else {
        sanitized
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_support::{TemporaryDirectory, install, mod_bytes};
    use crate::inspection::inspect_mod;

    #[test]
    fn launcher_library_missing_directory_is_empty() {
        let directory = TemporaryDirectory::new("library-empty");
        let library = ModLibrary::scan(&directory.paths()).expect("varrer");
        assert!(library.mods.is_empty());
        assert!(library.unreadable.is_empty());
    }

    #[test]
    fn launcher_library_lists_versions_newest_first() {
        let directory = TemporaryDirectory::new("library-versions");
        let paths = directory.paths();
        install(&paths, "core", "1.0.0", &[]);
        install(&paths, "demo", "0.9.0", &["core"]);
        install(&paths, "demo", "0.10.0", &["core"]);
        let library = ModLibrary::scan(&paths).expect("varrer");
        let versions: Vec<&str> = library
            .versions("demo")
            .iter()
            .map(|installed| installed.key.version.as_str())
            .collect();
        assert_eq!(versions, ["0.10.0", "0.9.0"]);
        assert_eq!(library.identifiers(), ["core", "demo"]);
        assert_eq!(
            library
                .latest("demo")
                .map(|found| found.dependencies.clone()),
            Some(vec!["core".to_string()])
        );
    }

    #[test]
    fn launcher_library_reports_corrupted_and_unsupported_files() {
        let directory = TemporaryDirectory::new("library-broken");
        let paths = directory.paths();
        fs::create_dir_all(paths.mods_directory()).expect("criar pasta");
        let mut corrupted = mod_bytes("demo", "1.0.0", "Demo", &[]);
        let last = corrupted.len() - 1;
        corrupted[last] ^= 0x55;
        fs::write(paths.mods_directory().join("corrupted.vmod"), corrupted).expect("gravar");
        let mut unsupported = mod_bytes("demo", "1.0.0", "Demo", &[]);
        unsupported[4] = 99;
        fs::write(paths.mods_directory().join("unsupported.vmod"), unsupported).expect("gravar");
        let library = ModLibrary::scan(&paths).expect("varrer");
        assert!(library.mods.is_empty());
        assert_eq!(library.unreadable.len(), 2);
    }

    #[test]
    fn launcher_library_import_asks_before_replacing() {
        let directory = TemporaryDirectory::new("library-import");
        let paths = directory.paths();
        let source = directory.path().join("source.vmod");
        fs::write(&source, mod_bytes("demo", "1.0.0", "Demo", &[])).expect("gravar");
        let first = import_mod(&paths, &source, false).expect("importar");
        assert!(matches!(first, ImportOutcome::Installed(_)));
        let second = import_mod(&paths, &source, false).expect("importar");
        assert!(matches!(second, ImportOutcome::AlreadyInstalled(_)));
        fs::write(&source, mod_bytes("demo", "1.0.0", "Outro", &[])).expect("gravar");
        let third = import_mod(&paths, &source, false).expect("importar");
        assert!(matches!(third, ImportOutcome::NeedsConfirmation { .. }));
        let fourth = import_mod(&paths, &source, true).expect("importar");
        assert!(matches!(fourth, ImportOutcome::Installed(_)));
        let library = ModLibrary::scan(&paths).expect("varrer");
        assert_eq!(library.mods.len(), 1);
        assert_eq!(library.mods[0].name, "Outro");
        remove_mod(&library.mods[0]).expect("remover");
        assert!(ModLibrary::scan(&paths).expect("varrer").mods.is_empty());
    }

    #[test]
    fn launcher_library_lists_repeated_version_as_unreadable() {
        let directory = TemporaryDirectory::new("library-repeated");
        let paths = directory.paths();
        let original = install(&paths, "demo", "1.0.0", &[]);
        fs::copy(&original, paths.mods_directory().join("copy.vmod")).expect("copiar");
        let library = ModLibrary::scan(&paths).expect("varrer");
        assert_eq!(library.mods.len(), 1);
        assert_eq!(library.unreadable.len(), 1);
    }

    #[test]
    fn launcher_library_inspection_keeps_only_texture_data() {
        let directory = TemporaryDirectory::new("library-inspect");
        let path = install(&directory.paths(), "demo", "1.0.0", &[]);
        let inspection = inspect_mod(&path).expect("inspecionar");
        assert_eq!(inspection.manifest.id, "demo");
        assert_eq!(inspection.groups.len(), 3);
        for group in &inspection.groups {
            for entry in &group.entries {
                assert_eq!(
                    entry.data.is_some(),
                    group.kind == VmodEntryKind::TexturePng
                );
            }
        }
    }
}
