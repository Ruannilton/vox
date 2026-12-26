use std::fs;
use std::path::Path;

use crate::config::{Config, ConfigError, update_ini_section_keys};

pub fn update_settings_text(existing: &str, values: &[(&str, &str, String)]) -> String {
    let line_ending = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut sections: Vec<&str> = Vec::new();
    for (section, _, _) in values {
        if !sections.contains(section) {
            sections.push(section);
        }
    }
    let mut updated = existing.to_owned();
    for target_section in sections {
        let pairs: Vec<(&str, &str)> = values
            .iter()
            .filter(|(section, _, _)| *section == target_section)
            .map(|(_, key, value)| (*key, value.as_str()))
            .collect();
        updated = update_ini_section_keys(&updated, target_section, &pairs, line_ending);
    }
    updated
}

pub fn write_settings(path: &Path, values: &[(&str, &str, String)]) -> Result<(), ConfigError> {
    let existing = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(ConfigError::Invalid(format!(
                "Falha ao ler '{}': {}",
                path.display(),
                error
            )));
        }
    };
    let updated = update_settings_text(&existing, values);
    Config::parse_from_str(&updated, &path.display().to_string())?;
    replace_file(path, &updated)
}

pub(crate) fn replace_file(path: &Path, text: &str) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            ConfigError::Invalid(format!(
                "Falha ao criar diretorio '{}': {}",
                parent.display(),
                err
            ))
        })?;
    }
    let temp_path = path.with_extension("ini.tmp");
    fs::write(&temp_path, text.as_bytes()).map_err(|err| {
        ConfigError::Invalid(format!(
            "Falha ao gravar arquivo temporario '{}': {}",
            temp_path.display(),
            err
        ))
    })?;
    if fs::rename(&temp_path, path).is_err() {
        let _ = fs::remove_file(path);
        fs::rename(&temp_path, path).map_err(|err| {
            let _ = fs::remove_file(&temp_path);
            ConfigError::Invalid(format!("Falha ao atualizar '{}': {}", path.display(), err))
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_catalog_writer_keeps_comments_line_endings_and_unknown_keys() {
        let existing = "; header\r\n[streaming]\r\nvision=8 ; distance\r\nmystery=1\r\n";
        let updated = update_settings_text(
            existing,
            &[
                ("streaming", "vision", "6".to_owned()),
                ("lighting", "mode", "unlit".to_owned()),
            ],
        );
        assert_eq!(
            updated,
            "; header\r\n[streaming]\r\nvision=6 ; distance\r\nmystery=1\r\n\r\n[lighting]\r\nmode=unlit\r\n"
        );
    }

    #[test]
    fn settings_catalog_writer_rejects_invalid_values_without_touching_the_file() {
        let path =
            std::env::temp_dir().join(format!("vox_write_settings_{}.ini", std::process::id()));
        fs::write(&path, "[streaming]\nvision=8\n").expect("escrever ini temporario");
        assert!(write_settings(&path, &[("streaming", "vision", "99".to_owned())]).is_err());
        assert_eq!(
            fs::read_to_string(&path).expect("ler ini"),
            "[streaming]\nvision=8\n"
        );
        let _ = fs::remove_file(&path);
    }
}
