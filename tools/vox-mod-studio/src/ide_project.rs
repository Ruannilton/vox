use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::ecs_modules::{
    COMPONENTS_DIRECTORY, EcsSourceFiles, EcsSourceKind, SHARED_DIRECTORY, SYSTEMS_DIRECTORY,
};
use crate::model::{ModProject, ScriptAsset, ScriptLanguage, WorldgenScriptAsset};

const IDE_PROJECTS_DIR_NAME: &str = ".vox-projects";
const VOX_MOD_SDK_C_HEADER: &str = include_str!("../../../sdk/c/vox_mod_sdk.h");
const VOX_ECS_SDK_C_HEADER: &str = include_str!("../../../sdk/c/vox_ecs_sdk.h");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdeLanguageProject {
    Rust,
    C,
    Slang,
}

impl IdeLanguageProject {
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::C => "c",
            Self::Slang => "slang",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust (Cargo / rust-analyzer)",
            Self::C => "C (Clang / compile_commands.json)",
            Self::Slang => "Slang (worldgen_api)",
        }
    }

    pub fn workspace_filename(self) -> &'static str {
        match self {
            Self::Rust => "vox-rust.code-workspace",
            Self::C => "vox-c.code-workspace",
            Self::Slang => "vox-slang.code-workspace",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PreparedIdeProject {
    pub language: IdeLanguageProject,
    pub work_root: PathBuf,
    pub project_dir: PathBuf,
    pub workspace_file: PathBuf,
    pub target_file: Option<PathBuf>,
}

pub fn resolve_work_root(project: &ModProject) -> PathBuf {
    if let Some(ref path) = project.source_path
        && path.is_dir()
    {
        return absolutize_path(path);
    }
    let fallback = env::temp_dir()
        .join("vox-mod-studio-ide")
        .join(&project.manifest.id);
    absolutize_path(&fallback)
}

pub(crate) fn absolutize_path(path: &Path) -> PathBuf {
    let absolute_path = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(current_directory) = env::current_dir() {
        current_directory.join(path)
    } else {
        path.to_path_buf()
    };
    let canonical_path = fs::canonicalize(&absolute_path).unwrap_or(absolute_path);
    strip_windows_verbatim_prefix(canonical_path)
}

pub fn sync_scripts_to_disk(project: &ModProject, work_root: &Path) -> Result<(), String> {
    if !project.scripts.is_empty() {
        let scripts_dir = work_root.join("scripts");
        fs::create_dir_all(&scripts_dir)
            .map_err(|err| format!("falha ao criar '{}': {err}", scripts_dir.display()))?;
        for script in &project.scripts {
            let file_path = scripts_dir.join(format!("{}.{}", script.name, script.language.extension()));
            fs::write(&file_path, script.source.as_bytes())
                .map_err(|err| format!("falha ao gravar '{}': {err}", file_path.display()))?;
        }
    }

    sync_ecs_sources_to_disk(project, work_root)?;

    if !project.worldgen_scripts.is_empty() {
        let worldgen_dir = work_root.join("worldgen");
        fs::create_dir_all(&worldgen_dir)
            .map_err(|err| format!("falha ao criar '{}': {err}", worldgen_dir.display()))?;
        for script in &project.worldgen_scripts {
            let file_path = worldgen_dir.join(format!("{}.slang", script.name));
            fs::write(&file_path, script.source.as_bytes())
                .map_err(|err| format!("falha ao gravar '{}': {err}", file_path.display()))?;
        }
    }

    Ok(())
}

pub(crate) fn sync_ecs_sources_to_disk(
    project: &ModProject,
    work_root: &Path,
) -> Result<(), String> {
    let ecs_dir = work_root.join("ecs");
    for script in &project.ecs_scripts {
        if script.source.is_empty() {
            continue;
        }
        let file_path = ecs_dir.join(format!("{}.{}", script.name, script.language.extension()));
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("falha ao criar '{}': {err}", parent.display()))?;
        }
        fs::write(&file_path, script.source.as_bytes())
            .map_err(|err| format!("falha ao gravar '{}': {err}", file_path.display()))?;
    }
    Ok(())
}

pub(crate) fn ecs_module_sources(project: &ModProject) -> EcsSourceFiles {
    project
        .ecs_scripts
        .iter()
        .filter(|script| {
            script.language == ScriptLanguage::Rust
                && !script.source.is_empty()
                && EcsSourceKind::of(&script.name, &project.manifest.id)
                    != EcsSourceKind::Standalone
        })
        .map(|script| (script.name.clone(), script.source.clone()))
        .collect()
}

pub(crate) fn store_ecs_module_sources(project: &mut ModProject, files: EcsSourceFiles) {
    let mod_id = project.manifest.id.clone();
    project.ecs_scripts.retain(|script| {
        script.language != ScriptLanguage::Rust
            || files.contains_key(&script.name)
            || matches!(
                EcsSourceKind::of(&script.name, &mod_id),
                EcsSourceKind::ModuleRoot | EcsSourceKind::Standalone
            )
    });
    for (name, source) in files {
        match project
            .ecs_scripts
            .iter_mut()
            .find(|script| script.name == name && script.language == ScriptLanguage::Rust)
        {
            Some(script) => script.source = source,
            None => project.ecs_scripts.push(ScriptAsset {
                name,
                language: ScriptLanguage::Rust,
                source,
                wasm_bytes: None,
                last_compile_log: String::new(),
                last_compile_ok: None,
            }),
        }
    }
    project
        .ecs_scripts
        .sort_by(|left, right| left.name.cmp(&right.name));
}

pub fn prepare_language_project(
    project: &ModProject,
    language: IdeLanguageProject,
    target_relative_file: Option<&str>,
) -> Result<PreparedIdeProject, String> {
    let work_root = resolve_work_root(project);
    sync_scripts_to_disk(project, &work_root)?;

    let projects_root = work_root.join(IDE_PROJECTS_DIR_NAME);
    fs::create_dir_all(&projects_root)
        .map_err(|err| format!("falha ao criar '{}': {err}", projects_root.display()))?;
    let _ = fs::write(projects_root.join(".gitignore"), "*\n");

    let project_dir = projects_root.join(language.dir_name());
    fs::create_dir_all(&project_dir)
        .map_err(|err| format!("falha ao criar '{}': {err}", project_dir.display()))?;

    let engine_root = find_engine_root(&work_root);
    match language {
        IdeLanguageProject::Rust => {
            generate_rust_project(project, &work_root, &project_dir, engine_root.as_deref())?;
        }
        IdeLanguageProject::C => {
            generate_c_project(project, &work_root, &project_dir)?;
        }
        IdeLanguageProject::Slang => {
            generate_slang_project(&work_root, &project_dir, engine_root.as_deref())?;
        }
    }

    let workspace_file = project_dir.join(language.workspace_filename());
    let target_file = target_relative_file.map(|rel| work_root.join(rel));

    Ok(PreparedIdeProject {
        language,
        work_root,
        project_dir,
        workspace_file,
        target_file,
    })
}

pub fn open_in_vscode(prepared: &PreparedIdeProject) -> Result<String, String> {
    let mut command = if let Some(code_exe) = find_vscode_executable() {
        Command::new(code_exe)
    } else {
        #[cfg(windows)]
        {
            let mut cmd = Command::new("cmd");
            cmd.arg("/C").arg("code");
            cmd
        }
        #[cfg(not(windows))]
        {
            Command::new("code")
        }
    };

    command.arg(&prepared.workspace_file);
    if let Some(ref target) = prepared.target_file
        && target.exists()
    {
        command.arg("--goto").arg(format!("{}:1:1", target.display()));
    }

    command
        .spawn()
        .map_err(|err| format!("falha ao iniciar VS Code: {err}"))?;

    Ok(format!(
        "VS Code aberto ({})",
        prepared.language.display_name()
    ))
}

pub fn reload_scripts_from_disk(
    project: &mut ModProject,
    work_root: &Path,
) -> Result<usize, String> {
    let mut updated = 0usize;

    let scripts_dir = work_root.join("scripts");
    if scripts_dir.is_dir() {
        updated += reload_wasm_script_dir(&scripts_dir, "", &mut project.scripts)?;
    }

    let ecs_dir = work_root.join("ecs");
    if ecs_dir.is_dir() {
        updated += reload_wasm_script_dir(&ecs_dir, "", &mut project.ecs_scripts)?;
        for directory in [COMPONENTS_DIRECTORY, SHARED_DIRECTORY, SYSTEMS_DIRECTORY] {
            let module_dir = ecs_dir.join(directory);
            if module_dir.is_dir() {
                updated += reload_wasm_script_dir(
                    &module_dir,
                    &format!("{directory}/"),
                    &mut project.ecs_scripts,
                )?;
            }
        }
    }

    let worldgen_dir = work_root.join("worldgen");
    if worldgen_dir.is_dir() {
        let entries = fs::read_dir(&worldgen_dir)
            .map_err(|err| format!("falha ao ler '{}': {err}", worldgen_dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("slang") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            if let Some(existing) = project
                .worldgen_scripts
                .iter_mut()
                .find(|s| s.name == stem)
            {
                if existing.source != content {
                    existing.source = content;
                    updated += 1;
                }
            } else {
                project.worldgen_scripts.push(WorldgenScriptAsset {
                    name: stem.to_string(),
                    source: content,
                    last_validate_log: String::new(),
                    last_validate_ok: None,
                });
                updated += 1;
            }
        }
    }

    Ok(updated)
}

fn reload_wasm_script_dir(
    dir: &Path,
    name_prefix: &str,
    target: &mut Vec<ScriptAsset>,
) -> Result<usize, String> {
    let mut updated = 0usize;
    let entries =
        fs::read_dir(dir).map_err(|err| format!("falha ao ler '{}': {err}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str());
        let language = match ext {
            Some("rs") => ScriptLanguage::Rust,
            Some("c") => ScriptLanguage::C,
            _ => continue,
        };
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let name = format!("{name_prefix}{stem}");
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        if let Some(existing) = target.iter_mut().find(|s| s.name == name) {
            if existing.source != content || existing.language != language {
                existing.source = content;
                existing.language = language;
                updated += 1;
            }
        } else {
            target.push(ScriptAsset {
                name,
                language,
                source: content,
                wasm_bytes: None,
                last_compile_log: String::new(),
                last_compile_ok: None,
            });
            updated += 1;
        }
    }
    Ok(updated)
}

fn generate_rust_project(
    project: &ModProject,
    work_root: &Path,
    project_dir: &Path,
    engine_root: Option<&Path>,
) -> Result<(), String> {
    let cargo_dir = project_dir.join(".cargo");
    fs::create_dir_all(&cargo_dir)
        .map_err(|err| format!("falha ao criar '{}': {err}", cargo_dir.display()))?;
    fs::write(
        cargo_dir.join("config.toml"),
        "[build]\ntarget = \"wasm32-unknown-unknown\"\n",
    )
    .map_err(|err| format!("falha ao gravar config.toml: {err}"))?;

    let members_dir = project_dir.join("members");
    fs::create_dir_all(&members_dir)
        .map_err(|err| format!("falha ao criar '{}': {err}", members_dir.display()))?;

    let mut member_paths = Vec::new();
    let mut active_dirs = BTreeSet::new();

    for script in &project.scripts {
        if script.language != ScriptLanguage::Rust {
            continue;
        }
        let crate_dir_name = format!("script_{}", sanitize_ident(&script.name));
        active_dirs.insert(crate_dir_name.clone());
        let member_dir = members_dir.join(&crate_dir_name);
        fs::create_dir_all(&member_dir)
            .map_err(|err| format!("falha ao criar '{}': {err}", member_dir.display()))?;

        let source_path = work_root.join("scripts").join(format!("{}.rs", script.name));
        let manifest = format!(
            "[package]\nname = \"vox_script_{id}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\npath = \"{src}\"\n",
            id = sanitize_ident(&script.name),
            src = to_toml_path(&source_path)
        );
        fs::write(member_dir.join("Cargo.toml"), manifest)
            .map_err(|err| format!("falha ao gravar Cargo.toml: {err}"))?;
        member_paths.push(format!("members/{}", crate_dir_name));
    }

    for script in &project.ecs_scripts {
        if script.language != ScriptLanguage::Rust || script.name.contains('/') {
            continue;
        }
        let crate_dir_name = format!("ecs_{}", sanitize_ident(&script.name));
        active_dirs.insert(crate_dir_name.clone());
        let member_dir = members_dir.join(&crate_dir_name);
        fs::create_dir_all(&member_dir)
            .map_err(|err| format!("falha ao criar '{}': {err}", member_dir.display()))?;

        let source_path = work_root.join("ecs").join(format!("{}.rs", script.name));
        let sdk_dep = engine_root
            .map(|root| root.join("crates").join("vox-mod-sdk"))
            .filter(|p| p.join("Cargo.toml").exists())
            .map(|p| {
                format!(
                    "\n[dependencies]\nvox-mod-sdk = {{ path = \"{}\" }}\nbytemuck = {{ version = \"1.19\", features = [\"derive\"] }}\n",
                    to_toml_path(&p)
                )
            })
            .unwrap_or_default();
        let manifest = format!(
            "[package]\nname = \"vox_ecs_{id}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\npath = \"{src}\"\n{sdk_dep}",
            id = sanitize_ident(&script.name),
            src = to_toml_path(&source_path),
            sdk_dep = sdk_dep
        );
        fs::write(member_dir.join("Cargo.toml"), manifest)
            .map_err(|err| format!("falha ao gravar Cargo.toml ECS: {err}"))?;
        member_paths.push(format!("members/{}", crate_dir_name));
    }

    let unified_source_path = work_root
        .join("ecs")
        .join(format!("{}.rs", project.manifest.id));
    let unified_crate_dir = format!("ecs_{}", sanitize_ident(&project.manifest.id));
    if !active_dirs.contains(&unified_crate_dir)
        && unified_source_path.exists()
        && (!project.ecs_components.is_empty() || !project.ecs_systems.is_empty())
    {
        active_dirs.insert(unified_crate_dir.clone());
        let member_dir = members_dir.join(&unified_crate_dir);
        fs::create_dir_all(&member_dir)
            .map_err(|err| format!("falha ao criar '{}': {err}", member_dir.display()))?;
        let sdk_dep = engine_root
            .map(|root| root.join("crates").join("vox-mod-sdk"))
            .filter(|p| p.join("Cargo.toml").exists())
            .map(|p| {
                format!(
                    "\n[dependencies]\nvox-mod-sdk = {{ path = \"{}\" }}\nbytemuck = {{ version = \"1.19\", features = [\"derive\"] }}\n",
                    to_toml_path(&p)
                )
            })
            .unwrap_or_default();
        let manifest = format!(
            "[package]\nname = \"vox_ecs_{id}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\npath = \"{src}\"\n{sdk_dep}",
            id = sanitize_ident(&project.manifest.id),
            src = to_toml_path(&unified_source_path),
            sdk_dep = sdk_dep
        );
        fs::write(member_dir.join("Cargo.toml"), manifest)
            .map_err(|err| format!("falha ao gravar Cargo.toml ECS unificado: {err}"))?;
        member_paths.push(format!("members/{}", unified_crate_dir));
    }

    if member_paths.is_empty() {
        let starter_name = "starter".to_string();
        active_dirs.insert(starter_name.clone());
        let starter_dir = members_dir.join(&starter_name);
        fs::create_dir_all(starter_dir.join("src"))
            .map_err(|err| format!("falha ao criar starter: {err}"))?;
        fs::write(
            starter_dir.join("Cargo.toml"),
            "[package]\nname = \"vox_starter_rust\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n",
        )
        .map_err(|err| format!("falha ao gravar starter Cargo.toml: {err}"))?;
        fs::write(starter_dir.join("src").join("lib.rs"), "")
            .map_err(|err| format!("falha ao gravar starter lib.rs: {err}"))?;
        member_paths.push("members/starter".to_string());
    }

    if let Ok(entries) = fs::read_dir(&members_dir) {
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && !active_dirs.contains(name)
                && entry.path().is_dir()
            {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    let members_list = member_paths
        .iter()
        .map(|m| format!("    \"{}\",", m))
        .collect::<Vec<_>>()
        .join("\n");
    let root_cargo = format!(
        "[workspace]\nresolver = \"2\"\nmembers = [\n{}\n]\n",
        members_list
    );
    fs::write(project_dir.join("Cargo.toml"), root_cargo)
        .map_err(|err| format!("falha ao gravar workspace Cargo.toml: {err}"))?;

    let vscode_dir = project_dir.join(".vscode");
    fs::create_dir_all(&vscode_dir)
        .map_err(|err| format!("falha ao criar '{}': {err}", vscode_dir.display()))?;

    let settings = json!({
        "rust-analyzer.linkedProjects": ["./Cargo.toml"],
        "rust-analyzer.cargo.target": "wasm32-unknown-unknown",
        "rust-analyzer.cargo.allTargets": false,
        "rust-analyzer.checkOnSave": true,
        "files.exclude": {
            "**/target": true,
            "**/*.wasm": true
        }
    });
    write_pretty_json(&vscode_dir.join("settings.json"), &settings)?;

    let extensions = json!({
        "recommendations": ["rust-lang.rust-analyzer"]
    });
    write_pretty_json(&vscode_dir.join("extensions.json"), &extensions)?;

    let workspace = json!({
        "folders": [
            { "name": "Projeto Rust (Cargo)", "path": "." },
            { "name": "Scripts (Estruturas)", "path": "../../scripts" },
            { "name": "Scripts ECS", "path": "../../ecs" }
        ],
        "settings": settings
    });
    write_pretty_json(
        &project_dir.join(IdeLanguageProject::Rust.workspace_filename()),
        &workspace,
    )?;

    Ok(())
}

fn generate_c_project(
    project: &ModProject,
    work_root: &Path,
    project_dir: &Path,
) -> Result<(), String> {
    let include_dir = project_dir.join("include");
    fs::create_dir_all(&include_dir)
        .map_err(|err| format!("falha ao criar '{}': {err}", include_dir.display()))?;
    fs::write(include_dir.join("vox_mod_sdk.h"), VOX_MOD_SDK_C_HEADER)
        .map_err(|err| format!("falha ao gravar vox_mod_sdk.h: {err}"))?;
    fs::write(include_dir.join("vox_ecs_sdk.h"), VOX_ECS_SDK_C_HEADER)
        .map_err(|err| format!("falha ao gravar vox_ecs_sdk.h: {err}"))?;

    let clang_path = find_clang_executable().unwrap_or_else(|| "clang".to_string());
    let include_str = to_toml_path(&include_dir);
    let dir_str = to_toml_path(project_dir);

    let mut compile_commands = Vec::new();
    for script in &project.scripts {
        if script.language == ScriptLanguage::C {
            let file_path = to_toml_path(&work_root.join("scripts").join(format!("{}.c", script.name)));
            compile_commands.push(json!({
                "directory": dir_str,
                "file": file_path,
                "arguments": [
                    clang_path,
                    "--target=wasm32-unknown-unknown",
                    "-nostdlib",
                    "-std=c11",
                    format!("-I{}", include_str),
                    "-c",
                    file_path
                ]
            }));
        }
    }
    for script in &project.ecs_scripts {
        if script.language == ScriptLanguage::C {
            let file_path = to_toml_path(&work_root.join("ecs").join(format!("{}.c", script.name)));
            compile_commands.push(json!({
                "directory": dir_str,
                "file": file_path,
                "arguments": [
                    clang_path,
                    "--target=wasm32-unknown-unknown",
                    "-nostdlib",
                    "-std=c11",
                    format!("-I{}", include_str),
                    "-c",
                    file_path
                ]
            }));
        }
    }
    write_pretty_json(&project_dir.join("compile_commands.json"), &Value::Array(compile_commands))?;

    let clangd_cfg = format!(
        "CompileFlags:\n  Add:\n    - \"--target=wasm32-unknown-unknown\"\n    - \"-std=c11\"\n    - \"-I{}\"\n    - \"-D__wasm32__\"\n",
        include_str
    );
    fs::write(project_dir.join(".clangd"), clangd_cfg)
        .map_err(|err| format!("falha ao gravar .clangd: {err}"))?;

    let vscode_dir = project_dir.join(".vscode");
    fs::create_dir_all(&vscode_dir)
        .map_err(|err| format!("falha ao criar '{}': {err}", vscode_dir.display()))?;

    let cpp_props = json!({
        "configurations": [
            {
                "name": "Vox WASM C",
                "includePath": [include_str],
                "defines": ["__wasm32__"],
                "compilerPath": clang_path,
                "cStandard": "c11",
                "intelliSenseMode": "clang-x64",
                "compileCommands": "${workspaceFolder}/compile_commands.json"
            }
        ],
        "version": 4
    });
    write_pretty_json(&vscode_dir.join("c_cpp_properties.json"), &cpp_props)?;

    let settings = json!({
        "C_Cpp.default.compileCommands": "${workspaceFolder}/compile_commands.json",
        "clangd.arguments": [format!("--compile-commands-dir={}", dir_str)],
        "files.associations": {
            "*.c": "c",
            "*.h": "c"
        }
    });
    write_pretty_json(&vscode_dir.join("settings.json"), &settings)?;

    let extensions = json!({
        "recommendations": [
            "llvm-vs-code-extensions.vscode-clangd",
            "ms-vscode.cpptools"
        ]
    });
    write_pretty_json(&vscode_dir.join("extensions.json"), &extensions)?;

    let workspace = json!({
        "folders": [
            { "name": "Projeto C (Clang)", "path": "." },
            { "name": "Scripts (Estruturas)", "path": "../../scripts" },
            { "name": "Scripts ECS", "path": "../../ecs" },
            { "name": "Headers SDK", "path": "./include" }
        ],
        "settings": settings
    });
    write_pretty_json(
        &project_dir.join(IdeLanguageProject::C.workspace_filename()),
        &workspace,
    )?;

    Ok(())
}

fn generate_slang_project(
    work_root: &Path,
    project_dir: &Path,
    engine_root: Option<&Path>,
) -> Result<(), String> {
    let mut search_paths = Vec::new();
    if let Some(root) = engine_root {
        let shaders = root.join("src").join("assets").join("shaders");
        if shaders.is_dir() {
            search_paths.push(to_toml_path(&shaders));
            let lib = shaders.join("lib");
            if lib.is_dir() {
                search_paths.push(to_toml_path(&lib));
            }
        }
    }
    search_paths.push(to_toml_path(&work_root.join("worldgen")));

    let vscode_dir = project_dir.join(".vscode");
    fs::create_dir_all(&vscode_dir)
        .map_err(|err| format!("falha ao criar '{}': {err}", vscode_dir.display()))?;

    let mut settings_map = serde_json::Map::new();
    settings_map.insert("slang.additionalSearchPaths".to_string(), json!(search_paths));
    if let Some(slangc) = find_slangc_executable(engine_root) {
        settings_map.insert("slang.slangcPath".to_string(), json!(to_toml_path(&slangc)));
    }
    settings_map.insert(
        "files.associations".to_string(),
        json!({ "*.slang": "slang" }),
    );
    let settings = Value::Object(settings_map);
    write_pretty_json(&vscode_dir.join("settings.json"), &settings)?;

    let extensions = json!({
        "recommendations": ["shader-slang.slang-language-extension"]
    });
    write_pretty_json(&vscode_dir.join("extensions.json"), &extensions)?;

    let workspace = json!({
        "folders": [
            { "name": "Shaders Worldgen (Slang)", "path": "../../worldgen" },
            { "name": "Config Slang", "path": "." }
        ],
        "settings": settings
    });
    write_pretty_json(
        &project_dir.join(IdeLanguageProject::Slang.workspace_filename()),
        &workspace,
    )?;

    Ok(())
}

fn find_engine_root(work_root: &Path) -> Option<PathBuf> {
    let mut seeds = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        seeds.push(cwd);
    }
    if let Ok(exe) = env::current_exe()
        && let Some(parent) = exe.parent()
    {
        seeds.push(parent.to_path_buf());
    }
    seeds.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    seeds.push(work_root.to_path_buf());

    for seed in seeds {
        let mut current = Some(seed.as_path());
        while let Some(dir) = current {
            if dir.join("crates").join("vox-mod-sdk").join("Cargo.toml").is_file() {
                return Some(dir.to_path_buf());
            }
            current = dir.parent();
        }
    }
    None
}

fn find_executable_in_path(executable_name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for directory in env::split_paths(&path_var) {
        let candidate = directory.join(executable_name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        if !executable_name.contains('.') {
            for suffix in [".exe", ".cmd"] {
                let with_suffix = directory.join(format!("{executable_name}{suffix}"));
                if with_suffix.is_file() {
                    return Some(with_suffix);
                }
            }
        }
    }
    None
}

fn find_vscode_executable() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Ok(local_app_data) = env::var("LOCALAPPDATA") {
            let candidate = PathBuf::from(local_app_data)
                .join("Programs")
                .join("Microsoft VS Code")
                .join("Code.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        for base in [
            r"C:\Program Files\Microsoft VS Code\Code.exe",
            r"C:\Program Files (x86)\Microsoft VS Code\Code.exe",
        ] {
            let candidate = PathBuf::from(base);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if let Some(code_cmd) = find_executable_in_path("code.cmd")
            && let Some(bin_dir) = code_cmd.parent()
            && let Some(root_dir) = bin_dir.parent()
        {
            let candidate = root_dir.join("Code.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        for name in ["code", "codium"] {
            if let Some(found) = find_executable_in_path(name) {
                return Some(found);
            }
        }
        let system_code = PathBuf::from("/usr/bin/code");
        system_code.is_file().then_some(system_code)
    }
}

fn find_clang_executable() -> Option<String> {
    if let Some(found) = find_executable_in_path("clang") {
        return Some(to_toml_path(&found));
    }
    #[cfg(windows)]
    {
        let fallback = Path::new(r"D:\Dev\tools\mingw64\bin\clang.exe");
        if fallback.is_file() {
            return Some(to_toml_path(fallback));
        }
    }
    None
}

fn find_slangc_executable(engine_root: Option<&Path>) -> Option<PathBuf> {
    let executable_name = format!("slangc{}", env::consts::EXE_SUFFIX);
    if let Some(root) = engine_root {
        let local = root.join("bin").join(&executable_name);
        if local.is_file() {
            return Some(local);
        }
    }
    if let Ok(sdk) = env::var("VULKAN_SDK") {
        for bin_dir in ["bin", "Bin"] {
            let candidate = PathBuf::from(&sdk).join(bin_dir).join(&executable_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    find_executable_in_path("slangc")
}

fn sanitize_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push_str("script");
    }
    out
}

fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path
    }
}

fn to_toml_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn write_pretty_json(path: &Path, value: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|err| format!("falha ao serializar JSON '{}': {err}", path.display()))?;
    fs::write(path, bytes)
        .map_err(|err| format!("falha ao gravar '{}': {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wasm_compiler::{starter_ecs_template, starter_template};

    #[test]
    fn resolve_work_root_absolutizes_relative_source_path() {
        let mut project = ModProject::new_starter();
        project.source_path = Some(PathBuf::from("."));
        let resolved = resolve_work_root(&project);
        assert!(resolved.is_absolute());
        assert!(!resolved.to_string_lossy().starts_with(r"\\?\"));
    }

    #[test]
    fn generate_rust_project_for_core_and_ecs_scripts_passes_cargo_check() {
        let work_root = env::temp_dir().join("vox_ide_test_rust");
        let _ = fs::remove_dir_all(&work_root);
        fs::create_dir_all(&work_root).unwrap();

        let mut project = ModProject::new_starter();
        project.source_path = Some(work_root.clone());
        project.scripts.push(ScriptAsset {
            name: "cacto".to_string(),
            language: ScriptLanguage::Rust,
            source: starter_template(ScriptLanguage::Rust, "cacto"),
            wasm_bytes: None,
            last_compile_log: String::new(),
            last_compile_ok: None,
        });
        project.ecs_scripts.push(ScriptAsset {
            name: "burn_counter".to_string(),
            language: ScriptLanguage::Rust,
            source: starter_ecs_template(ScriptLanguage::Rust, "burn_counter"),
            wasm_bytes: None,
            last_compile_log: String::new(),
            last_compile_ok: None,
        });

        let prepared =
            prepare_language_project(&project, IdeLanguageProject::Rust, Some("ecs/burn_counter.rs"))
                .unwrap();
        assert!(prepared.project_dir.join("Cargo.toml").is_file());
        assert!(prepared.project_dir.join(".cargo").join("config.toml").is_file());
        assert!(prepared.project_dir.join(".vscode").join("settings.json").is_file());
        assert!(prepared.workspace_file.is_file());

        let output = Command::new("cargo")
            .arg("check")
            .arg("--manifest-path")
            .arg(prepared.project_dir.join("Cargo.toml"))
            .arg("--target")
            .arg("wasm32-unknown-unknown")
            .output()
            .expect("cargo disponivel");
        assert!(
            output.status.success(),
            "cargo check falhou: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let _ = fs::remove_dir_all(&work_root);
    }

    #[test]
    fn generate_c_project_creates_valid_compile_commands_and_headers() {
        let work_root = env::temp_dir().join("vox_ide_test_c");
        let _ = fs::remove_dir_all(&work_root);
        fs::create_dir_all(&work_root).unwrap();

        let mut project = ModProject::new_starter();
        project.source_path = Some(work_root.clone());
        project.scripts.push(ScriptAsset {
            name: "pillar".to_string(),
            language: ScriptLanguage::C,
            source: starter_template(ScriptLanguage::C, "pillar"),
            wasm_bytes: None,
            last_compile_log: String::new(),
            last_compile_ok: None,
        });
        project.ecs_scripts.push(ScriptAsset {
            name: "ecs_c".to_string(),
            language: ScriptLanguage::C,
            source: starter_ecs_template(ScriptLanguage::C, "ecs_c"),
            wasm_bytes: None,
            last_compile_log: String::new(),
            last_compile_ok: None,
        });

        let prepared = prepare_language_project(&project, IdeLanguageProject::C, None).unwrap();
        assert!(prepared.project_dir.join("include").join("vox_mod_sdk.h").is_file());
        assert!(prepared.project_dir.join("include").join("vox_ecs_sdk.h").is_file());
        assert!(prepared.project_dir.join(".clangd").is_file());
        assert!(prepared.project_dir.join(".vscode").join("c_cpp_properties.json").is_file());
        let cc_raw = fs::read_to_string(prepared.project_dir.join("compile_commands.json")).unwrap();
        let cc_json: Value = serde_json::from_str(&cc_raw).unwrap();
        assert_eq!(cc_json.as_array().unwrap().len(), 2);

        let _ = fs::remove_dir_all(&work_root);
    }

    #[test]
    fn generate_slang_project_configures_search_paths_and_associations() {
        let work_root = env::temp_dir().join("vox_ide_test_slang");
        let _ = fs::remove_dir_all(&work_root);
        fs::create_dir_all(&work_root).unwrap();

        let mut project = ModProject::new_starter();
        project.source_path = Some(work_root.clone());
        project.worldgen_scripts.push(WorldgenScriptAsset {
            name: "custom_biome".to_string(),
            source: "import worldgen_api;\n".to_string(),
            last_validate_log: String::new(),
            last_validate_ok: None,
        });

        let prepared = prepare_language_project(&project, IdeLanguageProject::Slang, None).unwrap();
        let settings_raw =
            fs::read_to_string(prepared.project_dir.join(".vscode").join("settings.json")).unwrap();
        let settings: Value = serde_json::from_str(&settings_raw).unwrap();
        assert!(settings.get("slang.additionalSearchPaths").is_some());
        assert_eq!(settings["files.associations"]["*.slang"], "slang");

        let _ = fs::remove_dir_all(&work_root);
    }

    #[test]
    fn reload_scripts_from_disk_picks_up_external_vscode_edits() {
        let work_root = env::temp_dir().join("vox_ide_test_reload");
        let _ = fs::remove_dir_all(&work_root);
        fs::create_dir_all(&work_root).unwrap();

        let mut project = ModProject::new_starter();
        project.source_path = Some(work_root.clone());
        project.scripts.push(ScriptAsset {
            name: "cacto".to_string(),
            language: ScriptLanguage::Rust,
            source: "fn old() {}".to_string(),
            wasm_bytes: None,
            last_compile_log: String::new(),
            last_compile_ok: None,
        });
        sync_scripts_to_disk(&project, &work_root).unwrap();
        fs::write(work_root.join("scripts").join("cacto.rs"), "fn updated_in_vscode() {}").unwrap();

        let count = reload_scripts_from_disk(&mut project, &work_root).unwrap();
        assert_eq!(count, 1);
        assert_eq!(project.scripts[0].source, "fn updated_in_vscode() {}");

        let _ = fs::remove_dir_all(&work_root);
    }
}
