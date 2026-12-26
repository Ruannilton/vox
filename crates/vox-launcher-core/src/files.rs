use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::LauncherError;

static TEMPORARY_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), LauncherError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(io_error(parent))?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = parent.join(format!(".{file_name}.{}.tmp", unique_suffix()));
    let result = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(io_error(path))
}

pub(crate) fn unique_suffix() -> String {
    let counter = TEMPORARY_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{counter}", std::process::id())
}

pub(crate) fn io_error(path: &Path) -> impl FnOnce(io::Error) -> LauncherError + use<> {
    let path = path.to_path_buf();
    move |source| LauncherError::Io { path, source }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use vox_vpack::vmod::{VmodEntryKind, VmodInputEntry, vmod_encode};

    use super::unique_suffix;
    use crate::paths::LauncherPaths;
    use crate::worlds::TrashBin;

    pub(crate) struct TemporaryDirectory {
        path: PathBuf,
    }

    impl TemporaryDirectory {
        pub(crate) fn new(label: &str) -> Self {
            let nanoseconds = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("relógio do sistema")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "vox-launcher-{label}-{}-{nanoseconds}",
                unique_suffix()
            ));
            fs::create_dir_all(&path).expect("criar pasta temporária");
            Self { path }
        }

        pub(crate) fn path(&self) -> &Path {
            &self.path
        }

        pub(crate) fn paths(&self) -> LauncherPaths {
            LauncherPaths::new(self.path.clone())
        }
    }

    impl Drop for TemporaryDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    pub(crate) struct FakeTrash {
        directory: PathBuf,
        failure: Option<String>,
    }

    impl FakeTrash {
        pub(crate) fn new(root: &TemporaryDirectory) -> Self {
            Self {
                directory: root.path().join("lixeira"),
                failure: None,
            }
        }

        pub(crate) fn failing(root: &TemporaryDirectory) -> Self {
            Self {
                failure: Some("Lixeira indisponível".to_string()),
                ..Self::new(root)
            }
        }

        pub(crate) fn contains(&self, name: &str) -> bool {
            self.directory.join(name).is_dir()
        }
    }

    impl TrashBin for FakeTrash {
        fn send(&self, path: &Path) -> Result<(), String> {
            if let Some(reason) = &self.failure {
                return Err(reason.clone());
            }
            fs::create_dir_all(&self.directory).map_err(|error| error.to_string())?;
            let name = path.file_name().ok_or("caminho sem nome")?;
            fs::rename(path, self.directory.join(name)).map_err(|error| error.to_string())
        }
    }

    pub(crate) fn mod_bytes(id: &str, version: &str, name: &str, dependencies: &[&str]) -> Vec<u8> {
        let manifest = serde_json::json!({
            "id": id,
            "version": version,
            "name": name,
            "dependencies": dependencies,
        })
        .to_string();
        let entries = [
            VmodInputEntry {
                kind: VmodEntryKind::Manifest,
                path: "mod.json",
                data: manifest.as_bytes(),
            },
            VmodInputEntry {
                kind: VmodEntryKind::BlockJson,
                path: "blocks/pedra.json",
                data: b"{}",
            },
            VmodInputEntry {
                kind: VmodEntryKind::TexturePng,
                path: "textures/pedra.png",
                data: b"imagem",
            },
        ];
        vmod_encode(id, version, &entries).expect("codificar mod de teste")
    }

    pub(crate) fn install(
        paths: &LauncherPaths,
        id: &str,
        version: &str,
        dependencies: &[&str],
    ) -> PathBuf {
        let directory = paths.mods_directory();
        fs::create_dir_all(&directory).expect("criar pasta de mods");
        let path = directory.join(format!("{id}-{version}.vmod"));
        fs::write(&path, mod_bytes(id, version, id, dependencies)).expect("gravar mod de teste");
        path
    }

    #[cfg(unix)]
    pub(crate) fn write_script(path: &Path, body: &str) {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let mut child = Command::new("/bin/sh")
            .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .expect("iniciar shell");
        child
            .stdin
            .take()
            .expect("entrada do shell")
            .write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
            .expect("escrever script");
        assert!(child.wait().expect("aguardar shell").success());
    }
}
