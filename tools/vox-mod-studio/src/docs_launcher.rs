use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

const EMBEDDED_SDK_DOCS_HTML: &str = include_str!("../../../docs/sdk/index.html");
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SdkDocSection {
    Overview,
    Ecs,
    Structures,
    Worldgen,
}

impl SdkDocSection {
    pub fn anchor(self) -> &'static str {
        match self {
            Self::Overview => "#inicio",
            Self::Ecs => "#ecs",
            Self::Structures => "#estruturas",
            Self::Worldgen => "#worldgen",
        }
    }
}

pub fn resolve_sdk_docs_html_path(work_root: Option<&Path>) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Some(root) = work_root {
        for ancestor in root.ancestors() {
            candidates.push(ancestor.join("docs/sdk/index.html"));
        }
    }
    if let Ok(cwd) = env::current_dir() {
        for ancestor in cwd.ancestors() {
            candidates.push(ancestor.join("docs/sdk/index.html"));
        }
    }
    if let Ok(exe) = env::current_exe() {
        for ancestor in exe.ancestors() {
            candidates.push(ancestor.join("docs/sdk/index.html"));
        }
    }
    candidates.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/sdk/index.html"));

    if let Some(found) = candidates.into_iter().find(|path| path.is_file()) {
        return Ok(found);
    }

    let fallback_dir = env::temp_dir().join("vox-mod-studio-docs");
    fs::create_dir_all(&fallback_dir)
        .map_err(|err| format!("falha ao criar '{}': {err}", fallback_dir.display()))?;
    let fallback_file = fallback_dir.join("index.html");
    fs::write(&fallback_file, EMBEDDED_SDK_DOCS_HTML)
        .map_err(|err| format!("falha ao gravar '{}': {err}", fallback_file.display()))?;
    Ok(fallback_file)
}

pub fn format_file_url(path: &Path, section: SdkDocSection) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let raw = resolved.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let forward = stripped.replace('\\', "/").replace(' ', "%20");
    if forward.starts_with('/') {
        format!("file://{}{}", forward, section.anchor())
    } else {
        format!("file:///{}{}", forward, section.anchor())
    }
}

pub fn open_sdk_docs_in_browser(
    work_root: Option<&Path>,
    section: SdkDocSection,
) -> Result<String, String> {
    let html_path = resolve_sdk_docs_html_path(work_root)?;
    let url = format_file_url(&html_path, section);

    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        cmd.arg("/C").arg("start").arg("").arg(&url);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.spawn()
            .map_err(|err| format!("falha ao abrir navegador: {err}"))?;
    }

    #[cfg(not(target_os = "windows"))]
    {
        Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .map_err(|err| format!("falha ao abrir navegador: {err}"))?;
    }

    Ok(format!("Documentação SDK aberta ({})", section.anchor()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_sdk_docs_finds_on_disk_html() {
        let path = resolve_sdk_docs_html_path(None).expect("encontrar docs/sdk/index.html");
        assert!(path.is_file());
    }

    #[test]
    fn embedded_html_contains_all_sdk_sections() {
        for expected in [
            "id=\"inicio\"",
            "id=\"estrutura-mod\"",
            "id=\"ecs\"",
            "id=\"estruturas\"",
            "id=\"worldgen\"",
            "id=\"grafos\"",
            "id=\"formato-vmod\"",
            "id=\"boas-praticas\"",
            "id=\"exemplos\"",
        ] {
            assert!(
                EMBEDDED_SDK_DOCS_HTML.contains(expected),
                "seção ausente no HTML: {}",
                expected
            );
        }
    }

    #[test]
    fn format_file_url_strips_unc_and_appends_anchor() {
        let path = Path::new(r"\\?\D:\Dev\projects\vox\docs\sdk\index.html");
        let url = format_file_url(path, SdkDocSection::Ecs);
        assert_eq!(url, "file:///D:/Dev/projects/vox/docs/sdk/index.html#ecs");
    }
}
