use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use vox_save::SaveDirectory;

use crate::error::LauncherError;
use crate::files::{io_error, unique_suffix};
use crate::paths::LauncherPaths;
use crate::worlds::{WorldLocation, is_world_directory, world_folders};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedWorld {
    pub old_folder: String,
    pub new_folder: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transfer {
    Renamed,
    Copied,
}

pub fn resolve_saves_directory(
    paths: &LauncherPaths,
    slug: &str,
    chosen: &Path,
) -> Result<Option<PathBuf>, LauncherError> {
    let invalid = |reason: &str| LauncherError::InvalidSavesDirectory {
        path: chosen.to_path_buf(),
        reason: reason.to_string(),
    };
    if !chosen.is_absolute() {
        return Err(invalid("o caminho precisa ser completo"));
    }
    if same_directory(chosen, &paths.profile_saves_directory(slug)) {
        return Ok(None);
    }
    if !chosen.is_dir() {
        return Err(invalid("ela não existe"));
    }
    let resolved = fs::canonicalize(chosen).map_err(io_error(chosen))?;
    if fs::canonicalize(paths.profiles_directory())
        .is_ok_and(|profiles| resolved.starts_with(profiles))
    {
        return Err(invalid(
            "ela fica dentro das pastas dos perfis, que são apagadas junto com o perfil",
        ));
    }
    if resolved.ancestors().any(is_world_directory) {
        return Err(invalid("ela fica dentro da pasta de um mundo"));
    }
    let probe = chosen.join(format!(".vox-{}.tmp", unique_suffix()));
    fs::write(&probe, b"").map_err(|_| invalid("não é possível gravar nela"))?;
    fs::remove_file(&probe).map_err(io_error(&probe))?;
    Ok(Some(chosen.to_path_buf()))
}

pub fn move_worlds(
    location: &WorldLocation,
    destination: &Path,
) -> Result<Vec<MovedWorld>, LauncherError> {
    move_with(location, destination, transfer_world)
}

fn move_with(
    location: &WorldLocation,
    destination: &Path,
    transfer: impl Fn(&Path, &Path) -> Result<Transfer, LauncherError>,
) -> Result<Vec<MovedWorld>, LauncherError> {
    if same_directory(location.directory(), destination) {
        return Ok(Vec::new());
    }
    let mut folders = world_folders(location)?;
    folders.retain(|folder| is_world_directory(&location.world_directory(folder)));
    folders.sort();
    for folder in &folders {
        let directory = location.world_directory(folder);
        if SaveDirectory::is_locked(&directory) {
            let name = SaveDirectory::read_manifest(&directory)
                .map_or_else(|_| folder.clone(), |manifest| manifest.name);
            return Err(LauncherError::WorldInUse { name });
        }
    }
    fs::create_dir_all(destination).map_err(io_error(destination))?;
    let mut done: Vec<(MovedWorld, Transfer)> = Vec::new();
    for old_folder in folders {
        let new_folder = unused_folder(destination, &old_folder);
        let source = location.world_directory(&old_folder);
        match transfer(&source, &destination.join(&new_folder)) {
            Ok(kind) => done.push((
                MovedWorld {
                    old_folder,
                    new_folder,
                },
                kind,
            )),
            Err(error) => {
                undo(location, destination, &done)?;
                return Err(error);
            }
        }
    }
    for (world, kind) in &done {
        if *kind == Transfer::Copied {
            let _ = fs::remove_dir_all(location.world_directory(&world.old_folder));
        }
    }
    Ok(done.into_iter().map(|(world, _)| world).collect())
}

fn undo(
    location: &WorldLocation,
    destination: &Path,
    done: &[(MovedWorld, Transfer)],
) -> Result<(), LauncherError> {
    let mut failure = None;
    for (world, kind) in done.iter().rev() {
        let moved = destination.join(&world.new_folder);
        let result = match kind {
            Transfer::Renamed => fs::rename(&moved, location.world_directory(&world.old_folder)),
            Transfer::Copied => fs::remove_dir_all(&moved),
        };
        if let Err(error) = result {
            failure = Some(error);
        }
    }
    match failure {
        Some(error) => Err(LauncherError::MoveIncomplete {
            path: destination.to_path_buf(),
            reason: error.to_string(),
        }),
        None => Ok(()),
    }
}

fn transfer_world(source: &Path, destination: &Path) -> Result<Transfer, LauncherError> {
    if fs::rename(source, destination).is_ok() {
        return Ok(Transfer::Renamed);
    }
    copy_world(source, destination)?;
    Ok(Transfer::Copied)
}

fn copy_world(source: &Path, destination: &Path) -> Result<(), LauncherError> {
    fs::create_dir(destination).map_err(io_error(destination))?;
    let copied = copy_contents(source, destination);
    if copied.is_err() {
        let _ = fs::remove_dir_all(destination);
    }
    copied
}

fn copy_contents(source: &Path, destination: &Path) -> Result<(), LauncherError> {
    let mut files = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let directory = source.join(&relative);
        for entry in fs::read_dir(&directory).map_err(io_error(&directory))? {
            let entry = entry.map_err(io_error(&directory))?;
            let path = relative.join(entry.file_name());
            if entry.file_type().map_err(io_error(&directory))?.is_dir() {
                let target = destination.join(&path);
                fs::create_dir(&target).map_err(io_error(&target))?;
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    let manifests = SaveDirectory::manifest_paths(Path::new(""));
    files.sort_by_key(|file| manifests.iter().position(|manifest| manifest == file));
    for file in &files {
        let origin = source.join(file);
        let target = destination.join(file);
        fs::copy(&origin, &target).map_err(io_error(&target))?;
        flush_to_disk(&target).map_err(io_error(&target))?;
    }
    for file in &files {
        let origin = source.join(file);
        let target = destination.join(file);
        let expected = fs::metadata(&origin).map_err(io_error(&origin))?.len();
        let written = fs::metadata(&target).map_err(io_error(&target))?.len();
        if expected != written {
            return Err(io_error(&target)(io::Error::other(
                "a cópia ficou com tamanho diferente do original",
            )));
        }
    }
    Ok(())
}

fn flush_to_disk(file: &Path) -> io::Result<()> {
    fs::OpenOptions::new().write(true).open(file)?.sync_all()
}

fn unused_folder(destination: &Path, folder: &str) -> String {
    let mut candidate = folder.to_string();
    let mut number = 2u32;
    while destination.join(&candidate).exists() {
        candidate = format!("{folder}-{number}");
        number += 1;
    }
    candidate
}

fn same_directory(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_support::TemporaryDirectory;
    use crate::worlds::WorldStore;

    fn location_with_worlds(paths: &LauncherPaths, names: &[&str]) -> WorldLocation {
        let location = WorldLocation::profile_default(paths, "teste");
        let mut store = WorldStore::load(&location).expect("listar");
        for name in names {
            let folder = store.create(name, "1", &[]).expect("criar");
            let region = location.world_directory(&folder).join("regions/0.vxr");
            fs::write(region, name).expect("gravar região");
        }
        location
    }

    fn region(directory: &Path) -> String {
        fs::read_to_string(directory.join("regions/0.vxr")).expect("ler região")
    }

    fn moved(old_folder: &str, new_folder: &str) -> MovedWorld {
        MovedWorld {
            old_folder: old_folder.to_string(),
            new_folder: new_folder.to_string(),
        }
    }

    #[test]
    fn launcher_world_move_renames_repeated_names() {
        let directory = TemporaryDirectory::new("world-move");
        let paths = directory.paths();
        let location = location_with_worlds(&paths, &["a", "b"]);
        let destination = directory.path().join("destino");
        fs::create_dir_all(destination.join("a")).expect("criar pasta");
        fs::create_dir_all(location.world_directory("comum")).expect("criar pasta");
        let worlds = move_worlds(&location, &destination).expect("mover");
        assert_eq!(worlds, [moved("a", "a-2"), moved("b", "b")]);
        assert_eq!(region(&destination.join("a-2")), "a");
        assert_eq!(region(&destination.join("b")), "b");
        assert!(!location.world_directory("a").exists());
        assert!(location.world_directory("comum").is_dir());
        assert!(fs::read_dir(destination.join("a")).expect("ler").count() == 0);
    }

    #[test]
    fn launcher_world_move_copies_across_disks() {
        let directory = TemporaryDirectory::new("world-copy");
        let paths = directory.paths();
        let location = location_with_worlds(&paths, &["a"]);
        let source = location.world_directory("a");
        fs::copy(
            source.join("world.json"),
            source.join("world.previous.json"),
        )
        .expect("copiar");
        let destination = directory.path().join("outro-disco");
        fs::create_dir_all(&destination).expect("criar pasta");
        copy_world(&source, &destination.join("a")).expect("copiar");
        for file in ["world.json", "world.previous.json", "regions/0.vxr"] {
            assert_eq!(
                fs::read(source.join(file)).expect("origem"),
                fs::read(destination.join("a").join(file)).expect("destino")
            );
        }
        let second = directory.path().join("terceiro");
        let worlds = move_with(&location, &second, |source, destination| {
            copy_world(source, destination)?;
            Ok(Transfer::Copied)
        })
        .expect("mover");
        assert_eq!(worlds, [moved("a", "a")]);
        assert_eq!(region(&second.join("a")), "a");
        assert!(!source.exists());
    }

    #[test]
    fn launcher_world_move_failure_brings_worlds_back() {
        for copies in [false, true] {
            let directory = TemporaryDirectory::new("world-undo");
            let paths = directory.paths();
            let location = location_with_worlds(&paths, &["a", "b"]);
            let destination = directory.path().join("destino");
            let result = move_with(&location, &destination, |source, target| {
                if source.ends_with("b") {
                    return Err(io_error(source)(io::Error::other("disco cheio")));
                }
                if copies {
                    copy_world(source, target)?;
                    Ok(Transfer::Copied)
                } else {
                    transfer_world(source, target)
                }
            });
            assert!(matches!(result, Err(LauncherError::Io { .. })));
            assert_eq!(region(&location.world_directory("a")), "a");
            assert_eq!(region(&location.world_directory("b")), "b");
            assert!(!destination.join("a").exists());
        }
    }

    #[test]
    fn launcher_world_move_refuses_open_world() {
        let directory = TemporaryDirectory::new("world-move-open");
        let paths = directory.paths();
        let location = location_with_worlds(&paths, &["a", "b"]);
        let destination = directory.path().join("destino");
        let opened = SaveDirectory::open(&location.world_directory("b")).expect("abrir");
        assert!(matches!(
            move_worlds(&location, &destination),
            Err(LauncherError::WorldInUse { name }) if name == "b"
        ));
        assert!(location.world_directory("a").is_dir());
        assert!(!destination.exists());
        drop(opened);
    }

    #[test]
    fn launcher_world_folder_choice_is_validated() {
        let directory = TemporaryDirectory::new("world-choice");
        let paths = directory.paths();
        let location = location_with_worlds(&paths, &["a"]);
        let chosen = directory.path().join("mundos");
        fs::create_dir_all(&chosen).expect("criar pasta");
        assert_eq!(
            resolve_saves_directory(&paths, "teste", &chosen).expect("validar"),
            Some(chosen.clone())
        );
        assert_eq!(fs::read_dir(&chosen).expect("ler").count(), 0);
        assert_eq!(
            resolve_saves_directory(&paths, "teste", location.directory()).expect("validar"),
            None
        );
        let world = directory.path().join("mundo-solto");
        fs::create_dir_all(world.join("dentro")).expect("criar pasta");
        fs::write(world.join("world.json"), "{}").expect("gravar");
        for invalid in [
            PathBuf::from("relativa"),
            directory.path().join("sumida"),
            location.world_directory("a"),
            paths.profile_directory("teste"),
            world.clone(),
            world.join("dentro"),
        ] {
            assert!(
                matches!(
                    resolve_saves_directory(&paths, "teste", &invalid),
                    Err(LauncherError::InvalidSavesDirectory { .. })
                ),
                "{}",
                invalid.display()
            );
        }
    }
}
