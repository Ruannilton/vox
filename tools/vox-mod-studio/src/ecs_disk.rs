use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::ecs_modules::{
    COMPONENTS_DIRECTORY, EcsSourceFiles, SHARED_DIRECTORY, SYSTEMS_DIRECTORY,
};

#[derive(Clone, Debug, Default)]
pub(crate) struct EcsSourceLedger {
    root: PathBuf,
    sources: EcsSourceFiles,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ExternalEdits {
    pub(crate) updated: Vec<String>,
    pub(crate) conflicts: Vec<String>,
}

impl EcsSourceLedger {
    pub(crate) fn new(root: &Path, sources: EcsSourceFiles) -> Self {
        Self {
            root: root.to_path_buf(),
            sources,
        }
    }

    pub(crate) fn pull_external_edits(
        &self,
        root: &Path,
        files: &mut EcsSourceFiles,
    ) -> ExternalEdits {
        let mut edits = ExternalEdits::default();
        if self.root != root {
            return edits;
        }
        for (name, content) in read_sources(root, self.sources.keys()) {
            let known = self.sources.get(&name);
            if known == Some(&content) || files.get(&name) == Some(&content) {
                continue;
            }
            let is_unchanged_here = match known {
                Some(known) => files.get(&name) == Some(known),
                None => !files.contains_key(&name),
            };
            if is_unchanged_here {
                files.insert(name.clone(), content);
                edits.updated.push(name);
            } else {
                edits.conflicts.push(name);
            }
        }
        edits
    }

    pub(crate) fn take_disk_version(&self, root: &Path, files: &mut EcsSourceFiles) -> Vec<String> {
        let known_names: Vec<String> = files.keys().chain(self.sources.keys()).cloned().collect();
        let mut updated = Vec::new();
        for (name, content) in read_sources(root, known_names.iter()) {
            if files.get(&name) != Some(&content) {
                files.insert(name.clone(), content);
                updated.push(name);
            }
        }
        updated
    }

    pub(crate) fn record_written(&mut self, root: &Path, files: &EcsSourceFiles) {
        if self.root == root {
            for (name, known) in &self.sources {
                let path = source_path(root, name);
                if !files.contains_key(name)
                    && fs::read_to_string(&path).is_ok_and(|content| content == *known)
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
        *self = Self::new(root, files.clone());
    }
}

fn read_sources<'a>(
    root: &Path,
    known_names: impl Iterator<Item = &'a String>,
) -> BTreeMap<String, String> {
    let mut names: Vec<String> = known_names.cloned().collect();
    for directory in [COMPONENTS_DIRECTORY, SHARED_DIRECTORY, SYSTEMS_DIRECTORY] {
        let Ok(entries) = fs::read_dir(root.join("ecs").join(directory)) else {
            continue;
        };
        for entry in entries.flatten() {
            if let Some(stem) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".rs"))
            {
                names.push(format!("{directory}/{stem}"));
            }
        }
    }
    names
        .into_iter()
        .filter_map(|name| {
            let content = fs::read_to_string(source_path(root, &name)).ok()?;
            Some((name, content))
        })
        .collect()
}

fn source_path(root: &Path, name: &str) -> PathBuf {
    root.join("ecs").join(format!("{name}.rs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, name: &str, content: &str) {
        let path = source_path(root, name);
        fs::create_dir_all(path.parent().expect("pasta")).expect("criar pasta");
        fs::write(path, content).expect("gravar");
    }

    #[test]
    fn external_edits_are_merged_and_renamed_files_leave_the_disk() {
        let root = std::env::temp_dir().join(format!("vox_ecs_disk_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for name in ["demo", "systems/kept", "systems/renamed", "systems/edited"] {
            write(&root, name, "original");
        }
        let mut files: EcsSourceFiles =
            ["demo", "systems/kept", "systems/renamed", "systems/edited"]
                .into_iter()
                .map(|name| (name.to_string(), "original".to_string()))
                .collect();
        let mut ledger = EcsSourceLedger::new(&root, files.clone());

        write(&root, "systems/kept", "externo");
        write(&root, "systems/edited", "externo");
        write(&root, "shared/novo", "externo");
        files.insert("systems/edited".to_string(), "studio".to_string());
        let content = files.remove("systems/renamed").expect("arquivo");
        files.insert("systems/current".to_string(), content);

        let edits = ledger.pull_external_edits(&root, &mut files);
        assert_eq!(edits.updated, ["shared/novo", "systems/kept"]);
        assert_eq!(edits.conflicts, ["systems/edited"]);
        assert_eq!(files["systems/kept"], "externo");
        assert_eq!(files["systems/edited"], "studio");

        ledger.record_written(&root, &files);
        assert!(!source_path(&root, "systems/renamed").exists());
        assert!(source_path(&root, "systems/kept").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn another_folder_is_never_touched() {
        let root = std::env::temp_dir().join(format!("vox_ecs_disk_other_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        write(&root, "systems/antigo", "original");
        let mut ledger = EcsSourceLedger::new(
            Path::new("outra"),
            EcsSourceFiles::from([("systems/antigo".to_string(), "original".to_string())]),
        );
        ledger.record_written(&root, &EcsSourceFiles::new());
        assert!(source_path(&root, "systems/antigo").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
