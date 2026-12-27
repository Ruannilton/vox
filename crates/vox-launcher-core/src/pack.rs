use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde::{Deserialize, Serialize};

use crate::error::LauncherError;
use crate::files::{io_error, unique_suffix, write_atomic};
use crate::game::ensure_profile_config;
use crate::launch::GameBuild;
use crate::library::InstalledMod;
use crate::paths::LauncherPaths;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackState {
    Ready,
    Outdated,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildRecord {
    pub fingerprint: String,
    pub last_error: Option<String>,
    pub failed_fingerprint: Option<String>,
}

pub trait PackVerifier {
    fn verify(&self, paths: &LauncherPaths, slug: &str, pack: &Path) -> Result<(), LauncherError>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SkipVerification;

#[derive(Clone, Copy, Debug, Default)]
pub struct GameContentVerifier {
    pub build: GameBuild,
}

#[derive(Serialize)]
struct ModsList<'mods> {
    mods: Vec<&'mods Path>,
}

struct TemporaryFiles {
    mods_list: PathBuf,
    pack: PathBuf,
    identifier_map: PathBuf,
}

impl PackVerifier for SkipVerification {
    fn verify(
        &self,
        _paths: &LauncherPaths,
        _slug: &str,
        _pack: &Path,
    ) -> Result<(), LauncherError> {
        Ok(())
    }
}

impl PackVerifier for GameContentVerifier {
    fn verify(&self, paths: &LauncherPaths, slug: &str, pack: &Path) -> Result<(), LauncherError> {
        ensure_profile_config(paths, slug)?;
        let executable = paths.game_executable(self.build);
        let mut command = console_command(paths, &executable)?;
        command
            .arg("--check-content")
            .arg("--config")
            .arg(paths.profile_config(slug))
            .arg("--pack")
            .arg(pack);
        let output = command.output().map_err(io_error(&executable))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(LauncherError::VerificationFailed {
                message: failure_message(&output),
            })
        }
    }
}

impl Drop for TemporaryFiles {
    fn drop(&mut self) {
        for path in [&self.mods_list, &self.pack, &self.identifier_map] {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn pack_fingerprint(
    paths: &LauncherPaths,
    mods: &[InstalledMod],
) -> Result<String, LauncherError> {
    let tool = paths.pack_tool();
    if !tool.is_file() {
        return Err(LauncherError::ToolMissing { path: tool });
    }
    let tool_checksum = crc32fast::hash(&fs::read(&tool).map_err(io_error(&tool))?);
    let entries: Vec<(&str, &str, u32, u64)> = mods
        .iter()
        .map(|installed| {
            (
                installed.key.id.as_str(),
                installed.key.version.as_str(),
                installed.payload_checksum,
                installed.file_size,
            )
        })
        .collect();
    serde_json::to_string(&(entries, tool_checksum))
        .map_err(|source| LauncherError::Json { path: tool, source })
}

pub fn pack_state(paths: &LauncherPaths, slug: &str, mods: &[InstalledMod]) -> PackState {
    let fingerprint = match pack_fingerprint(paths, mods) {
        Ok(fingerprint) => fingerprint,
        Err(error) => return PackState::Failed(error.to_string()),
    };
    let record = read_record(paths, slug);
    match record.last_error {
        Some(error) if record.failed_fingerprint.as_ref() == Some(&fingerprint) => {
            PackState::Failed(error)
        }
        _ if record.fingerprint == fingerprint && paths.profile_pack(slug).is_file() => {
            PackState::Ready
        }
        _ => PackState::Outdated,
    }
}

pub fn build_pack(
    paths: &LauncherPaths,
    slug: &str,
    mods: &[InstalledMod],
    verifier: &dyn PackVerifier,
) -> Result<(), LauncherError> {
    let fingerprint = pack_fingerprint(paths, mods)?;
    let result = assemble_pack(paths, slug, mods, verifier);
    let record = match &result {
        Ok(()) => BuildRecord {
            fingerprint,
            last_error: None,
            failed_fingerprint: None,
        },
        Err(error) => BuildRecord {
            last_error: Some(error.to_string()),
            failed_fingerprint: Some(fingerprint),
            ..read_record(paths, slug)
        },
    };
    let written = write_record(paths, slug, &record);
    result.and(written)
}

fn assemble_pack(
    paths: &LauncherPaths,
    slug: &str,
    mods: &[InstalledMod],
    verifier: &dyn PackVerifier,
) -> Result<(), LauncherError> {
    let directory = paths.profile_directory(slug);
    fs::create_dir_all(&directory).map_err(io_error(&directory))?;
    let suffix = unique_suffix();
    let temporaries = TemporaryFiles {
        mods_list: directory.join(format!(".mods-{suffix}.json")),
        pack: directory.join(format!(".game-{suffix}.vpack")),
        identifier_map: directory.join(format!(".game-{suffix}.idmap.json")),
    };
    let list = ModsList {
        mods: mods
            .iter()
            .map(|installed| installed.path.as_path())
            .collect(),
    };
    let bytes = serde_json::to_vec(&list).map_err(|source| LauncherError::Json {
        path: temporaries.mods_list.clone(),
        source,
    })?;
    fs::write(&temporaries.mods_list, bytes).map_err(io_error(&temporaries.mods_list))?;

    let tool = paths.pack_tool();
    let mut command = console_command(paths, &tool)?;
    command
        .arg("--mods")
        .arg(&temporaries.mods_list)
        .arg("-o")
        .arg(&temporaries.pack)
        .arg("--idmap-out")
        .arg(&temporaries.identifier_map);
    let previous_identifier_map = paths.profile_idmap(slug);
    if previous_identifier_map.is_file() {
        command
            .arg("--previous-idmap")
            .arg(&previous_identifier_map);
    }
    let output = command.output().map_err(io_error(&tool))?;
    if !output.status.success() {
        return Err(LauncherError::PackFailed {
            message: failure_message(&output),
        });
    }
    if !temporaries.pack.is_file() {
        return Err(LauncherError::PackFailed {
            message: "o vox-pack terminou sem gerar o pacote".to_string(),
        });
    }
    verifier.verify(paths, slug, &temporaries.pack)?;

    if temporaries.identifier_map.is_file() {
        let identifier_map = paths.profile_idmap(slug);
        fs::rename(&temporaries.identifier_map, &identifier_map)
            .map_err(io_error(&identifier_map))?;
    }
    let pack = paths.profile_pack(slug);
    fs::rename(&temporaries.pack, &pack).map_err(io_error(&pack))
}

fn console_command(paths: &LauncherPaths, program: &Path) -> Result<Command, LauncherError> {
    if !program.is_file() {
        return Err(LauncherError::ToolMissing {
            path: program.to_path_buf(),
        });
    }
    let mut command = Command::new(program);
    command.current_dir(paths.root()).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
}

fn failure_message(output: &Output) -> String {
    [&output.stderr, &output.stdout]
        .into_iter()
        .map(|stream| String::from_utf8_lossy(stream).trim().to_string())
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| format!("o processo terminou com {}", output.status))
}

fn read_record(paths: &LauncherPaths, slug: &str) -> BuildRecord {
    fs::read(paths.profile_build(slug))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_record(
    paths: &LauncherPaths,
    slug: &str,
    record: &BuildRecord,
) -> Result<(), LauncherError> {
    let file = paths.profile_build(slug);
    let bytes = serde_json::to_vec_pretty(record).map_err(|source| LauncherError::Json {
        path: file.clone(),
        source,
    })?;
    write_atomic(&file, &bytes)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::files::test_support::{TemporaryDirectory, install, write_script};
    use crate::library::ModLibrary;

    const SUCCESSFUL_TOOL: &str = "printf pacote > \"$4\"\nprintf '{}' > \"$6\"";
    const FAILING_TOOL: &str = "printf parcial > \"$4\"\necho 'bloco repetido' >&2\nexit 1";

    struct RejectingVerifier;

    impl PackVerifier for RejectingVerifier {
        fn verify(
            &self,
            _paths: &LauncherPaths,
            _slug: &str,
            _pack: &Path,
        ) -> Result<(), LauncherError> {
            Err(LauncherError::VerificationFailed {
                message: "shader inválido".to_string(),
            })
        }
    }

    fn prepare(directory: &TemporaryDirectory, tool: &str) -> Vec<InstalledMod> {
        let paths = directory.paths();
        install(&paths, "core", "1.0.0", &[]);
        write_script(&paths.pack_tool(), tool);
        ModLibrary::scan(&paths).expect("varrer").mods
    }

    fn file_count(directory: &Path) -> usize {
        fs::read_dir(directory).expect("listar").count()
    }

    #[test]
    fn launcher_pack_success_marks_ready() {
        let directory = TemporaryDirectory::new("pack-success");
        let paths = directory.paths();
        let mods = prepare(&directory, SUCCESSFUL_TOOL);
        assert_eq!(pack_state(&paths, "teste", &mods), PackState::Outdated);
        build_pack(&paths, "teste", &mods, &SkipVerification).expect("montar");
        assert_eq!(pack_state(&paths, "teste", &mods), PackState::Ready);
        assert_eq!(file_count(&paths.profile_directory("teste")), 3);
        assert_eq!(pack_state(&paths, "teste", &[]), PackState::Outdated);
    }

    #[test]
    fn launcher_pack_failure_keeps_previous_pack() {
        let directory = TemporaryDirectory::new("pack-failure");
        let paths = directory.paths();
        let mods = prepare(&directory, FAILING_TOOL);
        fs::create_dir_all(paths.profile_directory("teste")).expect("criar pasta");
        fs::write(paths.profile_pack("teste"), "anterior").expect("gravar");
        let error = build_pack(&paths, "teste", &mods, &SkipVerification).expect_err("falhar");
        assert!(error.to_string().contains("bloco repetido"));
        let kept = fs::read_to_string(paths.profile_pack("teste")).expect("ler");
        assert_eq!(kept, "anterior");
        assert!(matches!(
            pack_state(&paths, "teste", &mods),
            PackState::Failed(_)
        ));
        assert_eq!(file_count(&paths.profile_directory("teste")), 2);
    }

    #[test]
    fn launcher_pack_verifier_failure_keeps_previous_pack() {
        let directory = TemporaryDirectory::new("pack-verifier");
        let paths = directory.paths();
        let mods = prepare(&directory, SUCCESSFUL_TOOL);
        fs::create_dir_all(paths.profile_directory("teste")).expect("criar pasta");
        fs::write(paths.profile_pack("teste"), "anterior").expect("gravar");
        let result = build_pack(&paths, "teste", &mods, &RejectingVerifier);
        assert!(matches!(
            result,
            Err(LauncherError::VerificationFailed { .. })
        ));
        let kept = fs::read_to_string(paths.profile_pack("teste")).expect("ler");
        assert_eq!(kept, "anterior");
        assert_eq!(file_count(&paths.profile_directory("teste")), 2);
    }
}

#[cfg(test)]
mod identifier_tests {
    use std::collections::{BTreeMap, HashSet};

    use vox_vpack::format::decode_vpack;
    use vox_vpack::vmod::{VmodEntryKind, VmodInputEntry, vmod_encode};

    use super::*;
    use crate::files::test_support::TemporaryDirectory;
    use crate::library::ModLibrary;

    fn install_block_mod(paths: &LauncherPaths, id: &str, blocks: &[&str]) {
        install_mod(paths, id, blocks, &[]);
    }

    fn install_mod(paths: &LauncherPaths, id: &str, blocks: &[&str], fluids: &[&str]) {
        let texture = fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/textures/andesite.png"),
        )
        .expect("ler textura");
        let manifest = serde_json::json!({ "id": id, "version": "1.0.0", "name": id }).to_string();
        let definitions: Vec<(String, String)> = blocks
            .iter()
            .map(|block| {
                let definition = serde_json::json!({
                    "name": block,
                    "mesh": "builtin:cube",
                    "texture": "andesite",
                });
                (format!("blocks/{block}.json"), definition.to_string())
            })
            .collect();
        let fluid_definitions: Vec<(String, String)> = fluids
            .iter()
            .map(|fluid| {
                let definition = serde_json::json!({ "name": fluid }).to_string();
                (format!("fluids/{fluid}.json"), definition)
            })
            .collect();
        let mut entries = vec![
            VmodInputEntry {
                kind: VmodEntryKind::Manifest,
                path: "mod.json",
                data: manifest.as_bytes(),
            },
            VmodInputEntry {
                kind: VmodEntryKind::TexturePng,
                path: "textures/andesite.png",
                data: &texture,
            },
        ];
        let biome = serde_json::json!({
            "name": "planicie",
            "climate": { "temperature": 0.0, "humidity": 0.0 },
            "base_height": 64.0,
            "surface_block": "pedra",
            "subsurface_block": "pedra",
            "deep_block": "pedra",
        })
        .to_string();
        if id == "core" {
            entries.push(VmodInputEntry {
                kind: VmodEntryKind::BiomeJson,
                path: "biomes/planicie.json",
                data: biome.as_bytes(),
            });
        }
        entries.extend(definitions.iter().map(|(path, data)| VmodInputEntry {
            kind: VmodEntryKind::BlockJson,
            path,
            data: data.as_bytes(),
        }));
        entries.extend(
            fluid_definitions
                .iter()
                .map(|(path, data)| VmodInputEntry {
                    kind: VmodEntryKind::FluidJson,
                    path,
                    data: data.as_bytes(),
                }),
        );
        fs::create_dir_all(paths.mods_directory()).expect("criar pasta de mods");
        fs::write(
            paths.mods_directory().join(format!("{id}-1.0.0.vmod")),
            vmod_encode(id, "1.0.0", &entries).expect("codificar mod"),
        )
        .expect("gravar mod");
    }

    fn built_identifiers(paths: &LauncherPaths, ids: &[&str]) -> BTreeMap<String, u32> {
        let library = ModLibrary::scan(paths).expect("varrer");
        let mods: Vec<InstalledMod> = ids
            .iter()
            .map(|id| library.latest(id).expect("mod instalado").clone())
            .collect();
        build_pack(paths, "teste", &mods, &SkipVerification).expect("montar");
        assert_eq!(pack_state(paths, "teste", &mods), PackState::Ready);
        let bytes = fs::read(paths.profile_pack("teste")).expect("ler pacote");
        let pack = decode_vpack(&bytes).expect("decodificar pacote");
        let map: BTreeMap<String, u32> =
            serde_json::from_slice(&fs::read(paths.profile_idmap("teste")).expect("ler mapa"))
                .expect("mapa válido");
        for (block_id, name) in pack.block_names.iter().enumerate() {
            if !name.is_empty() {
                assert_eq!(map[name], block_id as u32);
            }
        }
        for (fluid_id, name) in pack.fluid_names.iter().enumerate().skip(1) {
            if !name.is_empty() {
                assert_eq!(map[&format!("fluid/{name}")], fluid_id as u32);
            }
        }
        map
    }

    fn pack_tool() -> Option<PathBuf> {
        let tool = std::env::var_os("VOX_PACK_TOOL").map_or_else(
            || {
                Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                    "../../bin/vox-pack{}",
                    std::env::consts::EXE_SUFFIX
                ))
            },
            PathBuf::from,
        );
        if !tool.is_file() {
            eprintln!("vox-pack ausente em '{}': teste ignorado", tool.display());
            return None;
        }
        Some(tool)
    }

    #[test]
    fn launcher_pack_keeps_water_first_and_fluid_ids_across_builds() {
        let Some(tool) = pack_tool() else {
            return;
        };
        let directory = TemporaryDirectory::new("pack-fluids");
        let paths = directory.paths();
        fs::copy(&tool, paths.pack_tool()).expect("copiar vox-pack");
        install_mod(&paths, "core", &["pedra"], &["water", "acid"]);
        install_mod(&paths, "alfa", &[], &["lava", "oleo"]);
        install_mod(&paths, "zeta", &[], &["mercurio"]);

        let original = built_identifiers(&paths, &["core", "zeta"]);
        assert_eq!(original["fluid/core:water"], 1);
        let added = built_identifiers(&paths, &["core", "alfa", "zeta"]);
        for (name, assigned_id) in &original {
            assert_eq!(added[name], *assigned_id, "{name}");
        }
        assert_eq!(built_identifiers(&paths, &["core", "zeta"]), added);
        assert_eq!(built_identifiers(&paths, &["core", "alfa", "zeta"]), added);

        fs::write(
            paths.profile_idmap("teste"),
            r#"{"fluid/core:water":9,"fluid/core:acid":1,"fluid/alfa:lava":4,"fluid/x:y":999}"#,
        )
        .expect("gravar mapa");
        let repaired = built_identifiers(&paths, &["core", "alfa"]);
        assert_eq!(repaired["fluid/core:water"], 1);
        assert_eq!(repaired["fluid/alfa:lava"], 4);
        assert_eq!(repaired["fluid/alfa:oleo"], 2);
        assert_eq!(repaired["fluid/core:acid"], 3);
        assert!(!repaired.contains_key("fluid/x:y"));
    }

    #[test]
    fn launcher_pack_keeps_block_ids_across_builds() {
        let Some(tool) = pack_tool() else {
            return;
        };
        let directory = TemporaryDirectory::new("pack-identifiers");
        let paths = directory.paths();
        fs::copy(&tool, paths.pack_tool()).expect("copiar vox-pack");
        install_block_mod(&paths, "core", &["pedra"]);
        install_block_mod(&paths, "primeiro", &["alfa", "beta"]);
        install_block_mod(&paths, "segundo", &["gama", "delta", "epsilon"]);

        let original = built_identifiers(&paths, &["core", "primeiro"]);
        let removed = built_identifiers(&paths, &["core"]);
        assert_eq!(removed, original);
        let added = built_identifiers(&paths, &["core", "segundo"]);
        for (name, block_id) in &original {
            assert_eq!(added[name], *block_id, "{name}");
        }
        let restored = built_identifiers(&paths, &["core", "primeiro", "segundo"]);
        assert_eq!(restored, added);
        let distinct: HashSet<u32> = restored.values().copied().collect();
        assert_eq!(distinct.len(), restored.len());

        fs::write(
            paths.profile_idmap("teste"),
            r#"{"core:air":0,"":3,"core:pedra":7,"primeiro:alfa":7,"primeiro:beta":70000,"x:y":-1}"#,
        )
        .expect("gravar mapa");
        let repaired = built_identifiers(&paths, &["core", "primeiro"]);
        let distinct: HashSet<u32> = repaired.values().copied().collect();
        assert_eq!(distinct.len(), repaired.len());
        assert_eq!(repaired["core:pedra"], 7);
        assert_eq!(repaired["core:air"], 0);
        assert!(repaired.values().all(|block_id| *block_id <= 7));
    }
}
