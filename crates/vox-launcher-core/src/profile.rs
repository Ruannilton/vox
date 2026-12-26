use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::LauncherError;
use crate::files::{io_error, write_atomic};
use crate::launch::LaunchSettings;
use crate::library::ModLibrary;
use crate::paths::LauncherPaths;
use crate::worlds::{TrashBin, open_world_name};

pub(crate) const CORE_MOD_ID: &str = "core";
const FORMAT_VERSION: u32 = 1;
const DEFAULT_PROFILE_NAME: &str = "Padrão";
const FALLBACK_SLUG: &str = "perfil";
const MAXIMUM_SLUG_LENGTH: usize = 48;
const DEFAULT_NAVIGATION_WIDTH: f32 = 240.0;
const DEFAULT_INSPECTOR_WIDTH: f32 = 300.0;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileMod {
    pub id: String,
    pub version: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub format_version: u32,
    pub name: String,
    #[serde(default)]
    pub record_events: bool,
    #[serde(default, skip_serializing_if = "LaunchSettings::is_default")]
    pub launch: LaunchSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saves_directory: Option<PathBuf>,
    pub mods: Vec<ProfileMod>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredProfile {
    pub slug: String,
    pub profile: Profile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadableProfile {
    pub slug: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct ProfileStore {
    profiles: Vec<StoredProfile>,
    unreadable: Vec<UnreadableProfile>,
    core_version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherPreferences {
    pub last_profile: Option<String>,
    pub navigation_width: f32,
    pub inspector_width: f32,
    pub last_worlds: BTreeMap<String, String>,
}

impl ProfileStore {
    pub fn load(paths: &LauncherPaths, library: &ModLibrary) -> Result<Self, LauncherError> {
        let mut store = Self {
            core_version: library
                .latest(CORE_MOD_ID)
                .map(|installed| installed.key.version.clone())
                .unwrap_or_default(),
            ..Self::default()
        };
        let directory = paths.profiles_directory();
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                store.create_default(paths)?;
                return Ok(store);
            }
            Err(error) => return Err(io_error(&directory)(error)),
        };
        for entry in entries {
            let entry = entry.map_err(io_error(&directory))?;
            if !entry.file_type().map_err(io_error(&directory))?.is_dir() {
                continue;
            }
            let Ok(slug) = entry.file_name().into_string() else {
                continue;
            };
            let file = paths.profile_file(&slug);
            if !file.exists() {
                continue;
            }
            match read_profile(&file, &store.core_version) {
                Ok(profile) => store.profiles.push(StoredProfile { slug, profile }),
                Err(error) => store.unreadable.push(UnreadableProfile {
                    slug,
                    reason: error.to_string(),
                }),
            }
        }
        store.sort();
        store
            .unreadable
            .sort_by(|left, right| left.slug.cmp(&right.slug));
        Ok(store)
    }

    pub fn create(&mut self, paths: &LauncherPaths, name: &str) -> Result<String, LauncherError> {
        let name = validated_name(name)?;
        let slug = self.unused_slug(paths, &name);
        let mut profile = Profile {
            format_version: FORMAT_VERSION,
            name,
            record_events: false,
            launch: LaunchSettings::default(),
            saves_directory: None,
            mods: Vec::new(),
        };
        normalize(&mut profile, &self.core_version)?;
        self.save(
            paths,
            &StoredProfile {
                slug: slug.clone(),
                profile,
            },
        )?;
        Ok(slug)
    }

    pub fn rename(
        &mut self,
        paths: &LauncherPaths,
        slug: &str,
        name: &str,
    ) -> Result<(), LauncherError> {
        let name = validated_name(name)?;
        let mut stored = self.stored(slug)?.clone();
        stored.profile.name = name;
        self.save(paths, &stored)
    }

    pub fn duplicate(
        &mut self,
        paths: &LauncherPaths,
        slug: &str,
        name: &str,
    ) -> Result<String, LauncherError> {
        let name = validated_name(name)?;
        let mut profile = self.stored(slug)?.profile.clone();
        profile.name = name;
        let new_slug = self.unused_slug(paths, &profile.name);
        let source_config = paths.profile_config(slug);
        if source_config.exists() {
            let bytes = fs::read(&source_config).map_err(io_error(&source_config))?;
            write_atomic(&paths.profile_config(&new_slug), &bytes)?;
        }
        self.save(
            paths,
            &StoredProfile {
                slug: new_slug.clone(),
                profile,
            },
        )?;
        Ok(new_slug)
    }

    pub fn delete(
        &mut self,
        paths: &LauncherPaths,
        slug: &str,
        trash: &dyn TrashBin,
    ) -> Result<(), LauncherError> {
        let known = self.profiles.iter().any(|stored| stored.slug == slug)
            || self.unreadable.iter().any(|entry| entry.slug == slug);
        if !known || !is_single_directory_name(slug) {
            return Err(LauncherError::ProfileNotFound {
                slug: slug.to_string(),
            });
        }
        if let Some(name) = open_world_name(paths, slug)? {
            return Err(LauncherError::WorldInUse { name });
        }
        let directory = paths.profile_directory(slug);
        trash
            .send(&directory)
            .map_err(|reason| LauncherError::Trash {
                path: directory.clone(),
                reason,
            })?;
        self.profiles.retain(|stored| stored.slug != slug);
        self.unreadable.retain(|entry| entry.slug != slug);
        Ok(())
    }

    pub fn save(
        &mut self,
        paths: &LauncherPaths,
        stored: &StoredProfile,
    ) -> Result<(), LauncherError> {
        if !is_single_directory_name(&stored.slug) {
            return Err(LauncherError::ProfileNotFound {
                slug: stored.slug.clone(),
            });
        }
        let mut stored = stored.clone();
        require_known_format(u64::from(stored.profile.format_version))?;
        normalize(&mut stored.profile, &self.core_version)?;
        let file = paths.profile_file(&stored.slug);
        if file.exists() {
            let text = fs::read(&file).map_err(io_error(&file))?;
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&text)
                && let Some(version) = value
                    .get("format_version")
                    .and_then(serde_json::Value::as_u64)
            {
                require_known_format(version)?;
            }
        }
        let bytes =
            serde_json::to_vec_pretty(&stored.profile).map_err(|source| LauncherError::Json {
                path: file.clone(),
                source,
            })?;
        write_atomic(&file, &bytes)?;
        self.profiles
            .retain(|existing| existing.slug != stored.slug);
        self.unreadable.retain(|entry| entry.slug != stored.slug);
        self.profiles.push(stored);
        self.sort();
        Ok(())
    }

    pub fn profiles(&self) -> &[StoredProfile] {
        &self.profiles
    }

    pub fn unreadable(&self) -> &[UnreadableProfile] {
        &self.unreadable
    }

    pub fn find(&self, slug: &str) -> Option<&StoredProfile> {
        self.profiles.iter().find(|stored| stored.slug == slug)
    }

    fn create_default(&mut self, paths: &LauncherPaths) -> Result<(), LauncherError> {
        let slug = self.create(paths, DEFAULT_PROFILE_NAME)?;
        let default_config = paths.default_config();
        if default_config.exists() {
            let bytes = fs::read(&default_config).map_err(io_error(&default_config))?;
            write_atomic(&paths.profile_config(&slug), &bytes)?;
        }
        Ok(())
    }

    fn stored(&self, slug: &str) -> Result<&StoredProfile, LauncherError> {
        self.find(slug)
            .ok_or_else(|| LauncherError::ProfileNotFound {
                slug: slug.to_string(),
            })
    }

    fn unused_slug(&self, paths: &LauncherPaths, name: &str) -> String {
        let base = slug_from_name(name, FALLBACK_SLUG);
        let mut candidate = base.clone();
        let mut number = 2u32;
        while self.find(&candidate).is_some() || paths.profile_directory(&candidate).exists() {
            candidate = format!("{base}-{number}");
            number += 1;
        }
        candidate
    }

    fn sort(&mut self) {
        self.profiles
            .sort_by_key(|stored| (stored.profile.name.to_lowercase(), stored.slug.clone()));
    }
}

impl LauncherPreferences {
    pub fn load(paths: &LauncherPaths) -> Self {
        fs::read(paths.preferences_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, paths: &LauncherPaths) -> Result<(), LauncherError> {
        let file = paths.preferences_file();
        let bytes = serde_json::to_vec_pretty(self).map_err(|source| LauncherError::Json {
            path: file.clone(),
            source,
        })?;
        write_atomic(&file, &bytes)
    }
}

impl Default for LauncherPreferences {
    fn default() -> Self {
        Self {
            last_profile: None,
            navigation_width: DEFAULT_NAVIGATION_WIDTH,
            inspector_width: DEFAULT_INSPECTOR_WIDTH,
            last_worlds: BTreeMap::new(),
        }
    }
}

fn read_profile(file: &Path, core_version: &str) -> Result<Profile, LauncherError> {
    let bytes = fs::read(file).map_err(io_error(file))?;
    let json_error = |source| LauncherError::Json {
        path: file.to_path_buf(),
        source,
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(json_error)?;
    match value.get("format_version") {
        Some(version) if version.as_u64() == Some(u64::from(FORMAT_VERSION)) => {}
        Some(version) => {
            return Err(LauncherError::UnknownFormatVersion {
                version: version.to_string(),
            });
        }
        None => {
            return Err(LauncherError::UnknownFormatVersion {
                version: "ausente".to_string(),
            });
        }
    }
    let mut profile: Profile = serde_json::from_value(value).map_err(json_error)?;
    normalize(&mut profile, core_version)?;
    Ok(profile)
}

fn require_known_format(version: u64) -> Result<(), LauncherError> {
    if version == u64::from(FORMAT_VERSION) {
        Ok(())
    } else {
        Err(LauncherError::UnknownFormatVersion {
            version: version.to_string(),
        })
    }
}

fn normalize(profile: &mut Profile, core_version: &str) -> Result<(), LauncherError> {
    let mut identifiers = HashSet::new();
    for entry in &profile.mods {
        if !identifiers.insert(entry.id.as_str()) {
            return Err(LauncherError::DuplicateMod {
                id: entry.id.clone(),
            });
        }
    }
    let mut core = match profile
        .mods
        .iter()
        .position(|entry| entry.id == CORE_MOD_ID)
    {
        Some(index) => profile.mods.remove(index),
        None => ProfileMod {
            id: CORE_MOD_ID.to_string(),
            version: String::new(),
            enabled: true,
        },
    };
    core.enabled = true;
    if core.version.is_empty() {
        core.version = core_version.to_string();
    }
    profile.mods.insert(0, core);
    Ok(())
}

fn validated_name(name: &str) -> Result<String, LauncherError> {
    let name = name.trim();
    if name.is_empty() {
        Err(LauncherError::InvalidProfileName)
    } else {
        Ok(name.to_string())
    }
}

pub(crate) fn is_single_directory_name(slug: &str) -> bool {
    !slug.is_empty() && slug != "." && slug != ".." && !slug.contains(['/', '\\', ':'])
}

pub(crate) fn slug_from_name(name: &str, fallback: &str) -> String {
    let mut slug = String::new();
    for character in name.chars().flat_map(char::to_lowercase) {
        let folded = match character {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            '\u{300}'..='\u{36f}' => continue,
            other => other,
        };
        if folded.is_ascii_lowercase() || folded.is_ascii_digit() {
            slug.push(folded);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(MAXIMUM_SLUG_LENGTH);
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        fallback.to_string()
    } else if is_reserved_name(slug) {
        format!("{slug}-{fallback}")
    } else {
        slug.to_string()
    }
}

fn is_reserved_name(slug: &str) -> bool {
    let numbered_device = slug.len() == 4
        && (slug.starts_with("com") || slug.starts_with("lpt"))
        && slug.ends_with(|character: char| character.is_ascii_digit());
    matches!(slug, "con" | "prn" | "aux" | "nul") || numbered_device
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_support::{FakeTrash, TemporaryDirectory, install};
    use crate::launch::{FlagValue, GameBuild};

    fn open(paths: &LauncherPaths) -> ProfileStore {
        let library = ModLibrary::scan(paths).expect("varrer");
        ProfileStore::load(paths, &library).expect("carregar")
    }

    #[test]
    fn launcher_profile_first_run_creates_default_with_config() {
        let directory = TemporaryDirectory::new("profile-first");
        let paths = directory.paths();
        install(&paths, "core", "1.0.0", &[]);
        fs::write(paths.default_config(), "[render]\n").expect("gravar");
        let store = open(&paths);
        let stored = store.find("padrao").expect("perfil padrão");
        assert_eq!(stored.profile.name, "Padrão");
        assert_eq!(stored.profile.mods[0].id, "core");
        assert_eq!(stored.profile.mods[0].version, "1.0.0");
        assert!(paths.profile_config("padrao").exists());
        assert_eq!(open(&paths).profiles().len(), 1);
    }

    #[test]
    fn launcher_profile_slugs_are_safe_and_unique() {
        assert_eq!(
            slug_from_name("Sobrevivência Ação!", FALLBACK_SLUG),
            "sobrevivencia-acao"
        );
        assert_eq!(slug_from_name("CON", FALLBACK_SLUG), "con-perfil");
        assert_eq!(slug_from_name("com1", FALLBACK_SLUG), "com1-perfil");
        assert_eq!(slug_from_name("../..", FALLBACK_SLUG), "perfil");
        let directory = TemporaryDirectory::new("profile-slug");
        let paths = directory.paths();
        let mut store = open(&paths);
        assert_eq!(store.create(&paths, "Teste").expect("criar"), "teste");
        assert_eq!(store.create(&paths, "teste").expect("criar"), "teste-2");
        assert!(store.create(&paths, "  ").is_err());
    }

    #[test]
    fn launcher_profile_rename_duplicate_delete() {
        let directory = TemporaryDirectory::new("profile-edit");
        let paths = directory.paths();
        let mut store = open(&paths);
        let slug = store.create(&paths, "Um").expect("criar");
        store.rename(&paths, &slug, "Dois").expect("renomear");
        fs::write(paths.profile_config(&slug), "[render]\n").expect("gravar");
        fs::write(paths.profile_pack(&slug), "pacote").expect("gravar");
        let copy = store.duplicate(&paths, &slug, "Três").expect("duplicar");
        assert!(paths.profile_config(&copy).exists());
        assert!(!paths.profile_pack(&copy).exists());
        let trash = FakeTrash::new(&directory);
        assert!(store.delete(&paths, "..", &trash).is_err());
        store.delete(&paths, &slug, &trash).expect("excluir");
        assert!(!paths.profile_directory(&slug).exists());
        assert!(store.find(&slug).is_none());
    }

    #[test]
    fn launcher_profile_rejects_unknown_format_and_repeated_mod() {
        let directory = TemporaryDirectory::new("profile-invalid");
        let paths = directory.paths();
        let future = r#"{"format_version":9,"name":"Futuro","mods":[]}"#;
        let repeated = r#"{"format_version":1,"name":"Repetido","mods":[
            {"id":"demo","version":"1","enabled":true},
            {"id":"demo","version":"2","enabled":true}]}"#;
        for (slug, text) in [("futuro", future), ("repetido", repeated)] {
            fs::create_dir_all(paths.profile_directory(slug)).expect("criar pasta");
            fs::write(paths.profile_file(slug), text).expect("gravar");
        }
        let mut store = open(&paths);
        assert!(store.profiles().is_empty());
        assert_eq!(store.unreadable().len(), 2);
        let replacement = StoredProfile {
            slug: "futuro".to_string(),
            profile: Profile {
                format_version: 1,
                name: "Outro".to_string(),
                record_events: false,
                launch: LaunchSettings::default(),
                saves_directory: None,
                mods: Vec::new(),
            },
        };
        assert!(store.save(&paths, &replacement).is_err());
        let kept = fs::read_to_string(paths.profile_file("futuro")).expect("ler");
        assert_eq!(kept, future);
    }

    #[test]
    fn launcher_launch_profile_omits_defaults() {
        let directory = TemporaryDirectory::new("profile-launch");
        let paths = directory.paths();
        let mut store = open(&paths);
        let slug = store.create(&paths, "Um").expect("criar");
        let plain = fs::read_to_string(paths.profile_file(&slug)).expect("ler");
        assert!(!plain.contains("launch") && !plain.contains("saves_directory"));
        let mut stored = store.find(&slug).expect("perfil").clone();
        stored.profile.launch.build = GameBuild::Debug;
        stored
            .profile
            .launch
            .flags
            .insert("--journal".to_string(), FlagValue::Enabled(true));
        stored.profile.saves_directory = Some(directory.path().join("mundos"));
        store.save(&paths, &stored).expect("salvar");
        let copy = store.duplicate(&paths, &slug, "Dois").expect("duplicar");
        let reopened = open(&paths);
        for slug in [&slug, &copy] {
            let profile = &reopened.find(slug).expect("perfil").profile;
            assert_eq!(profile.launch, stored.profile.launch);
            assert_eq!(profile.saves_directory, stored.profile.saves_directory);
        }
    }

    #[test]
    fn launcher_profile_preferences_round_trip() {
        let directory = TemporaryDirectory::new("profile-preferences");
        let paths = directory.paths();
        let mut preferences = LauncherPreferences::load(&paths);
        assert_eq!(preferences.navigation_width, 240.0);
        assert_eq!(preferences.inspector_width, 300.0);
        preferences.last_profile = Some("padrao".to_string());
        preferences.save(&paths).expect("gravar");
        assert_eq!(LauncherPreferences::load(&paths), preferences);
    }
}
