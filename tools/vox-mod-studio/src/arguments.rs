use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use vox_vpack::vmod::vmod_decode;

use crate::model::ModProject;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StudioArguments {
    pub(crate) create_new: bool,
    pub(crate) library_directory: Option<PathBuf>,
    pub(crate) mod_path: Option<PathBuf>,
}

impl StudioArguments {
    pub(crate) fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut remaining = arguments.into_iter();
        while let Some(argument) = remaining.next() {
            match argument.as_str() {
                "--new" => parsed.create_new = true,
                "--library" => {
                    let directory = remaining
                        .next()
                        .filter(|value| !value.is_empty() && !value.starts_with("--"))
                        .ok_or_else(|| "--library exige uma pasta".to_string())?;
                    parsed.library_directory = Some(PathBuf::from(directory));
                }
                option if option.starts_with("--") => {
                    return Err(format!("opção desconhecida: {option}"));
                }
                _ => {
                    if parsed.mod_path.is_some() {
                        return Err(format!("apenas um caminho é aceito; sobrou: {argument}"));
                    }
                    parsed.mod_path = Some(PathBuf::from(argument));
                }
            }
        }
        if parsed.create_new && parsed.mod_path.is_some() {
            return Err("--new não aceita um caminho de mod".to_string());
        }
        Ok(parsed)
    }
}

pub(crate) fn new_mod_project(library_directory: Option<&Path>) -> ModProject {
    let mut project = ModProject::new_starter();
    if let Some(directory) = library_directory {
        project.manifest.id = unused_mod_id(&project.manifest.id, &library_mod_ids(directory));
    }
    project
}

pub(crate) fn export_file_name(mod_id: &str, version: &str) -> String {
    format!(
        "{}-{}.vmod",
        sanitize_file_name_part(mod_id),
        sanitize_file_name_part(version)
    )
}

fn library_mod_ids(directory: &Path) -> BTreeSet<String> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return BTreeSet::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("vmod"))
        })
        .filter_map(|path| std::fs::read(path).ok())
        .filter_map(|bytes| vmod_decode(&bytes).ok())
        .map(|archive| archive.mod_id)
        .collect()
}

fn unused_mod_id(base_id: &str, used_ids: &BTreeSet<String>) -> String {
    if !used_ids.contains(base_id) {
        return base_id.to_string();
    }
    let mut number = 2_usize;
    loop {
        let candidate = format!("{base_id}_{number}");
        if !used_ids.contains(&candidate) {
            return candidate;
        }
        number += 1;
    }
}

fn sanitize_file_name_part(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '.' | '-' | '_' | '+') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<StudioArguments, String> {
        StudioArguments::parse(arguments.iter().map(|argument| argument.to_string()))
    }

    #[test]
    fn studio_arguments_empty_keeps_default_behaviour() {
        assert_eq!(parse(&[]), Ok(StudioArguments::default()));
    }

    #[test]
    fn studio_arguments_accept_any_order() {
        let expected = StudioArguments {
            create_new: true,
            library_directory: Some(PathBuf::from("mods")),
            mod_path: None,
        };
        assert_eq!(parse(&["--new", "--library", "mods"]), Ok(expected.clone()));
        assert_eq!(parse(&["--library", "mods", "--new"]), Ok(expected));
        assert_eq!(
            parse(&["a.vmod", "--library", "mods"]),
            parse(&["--library", "mods", "a.vmod"])
        );
    }

    #[test]
    fn studio_arguments_reject_invalid_input() {
        for arguments in [
            &["--library"][..],
            &["--library", "--new"],
            &["--unknown"],
            &["a", "b"],
            &["--new", "a"],
        ] {
            assert!(parse(arguments).is_err(), "{arguments:?}");
        }
    }

    #[test]
    fn studio_arguments_new_mod_id_skips_used_ids() {
        let used_ids = BTreeSet::from(["meu_mod".to_string(), "meu_mod_2".to_string()]);
        assert_eq!(unused_mod_id("meu_mod", &used_ids), "meu_mod_3");
        assert_eq!(unused_mod_id("outro", &used_ids), "outro");
    }

    #[test]
    fn studio_arguments_export_file_name_is_sanitized() {
        assert_eq!(
            export_file_name("meu_mod", "1.0/a:b"),
            "meu_mod-1.0_a_b.vmod"
        );
    }
}
