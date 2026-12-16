use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use vox_vpack::vmod::has_wasm_magic;

use crate::model::ScriptLanguage;

const VOX_MOD_SDK_C_HEADER: &str = include_str!("../../../sdk/c/vox_mod_sdk.h");
static TEMP_BUILD_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WasmExportSummary {
    pub has_memory: bool,
    pub has_on_generate: bool,
    pub has_on_event: bool,
    pub has_on_unload: bool,
    pub exports: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct CompileScriptResult {
    pub wasm_bytes: Option<Vec<u8>>,
    #[allow(dead_code)]
    pub export_summary: Option<WasmExportSummary>,
    pub log: String,
    pub success: bool,
}

pub fn starter_template(language: ScriptLanguage, script_name: &str) -> String {
    match language {
        ScriptLanguage::C => r#"#include "vox_mod_sdk.h"

VOX_EXPORT(mod_on_generate)
void mod_on_generate(
    uint32_t seed,
    uint32_t rotation_yaw,
    int32_t anchor_x,
    int32_t anchor_y,
    int32_t anchor_z
) {
    (void)seed;
    (void)rotation_yaw;
    (void)anchor_x;
    (void)anchor_y;
    (void)anchor_z;

    uint16_t main_block = vox_palette_block("main");
    if (main_block == 0) {
        return;
    }

    int32_t height = (int32_t)vox_param("height", 6.0f);
    if (height < 1) {
        height = 1;
    }
    if (height > 32) {
        height = 32;
    }

    EmittedVoxel buffer[32];
    for (int32_t y = 0; y < height; ++y) {
        buffer[y].x = 0;
        buffer[y].y = y;
        buffer[y].z = 0;
        buffer[y].block_id = main_block;
        buffer[y].padding = 0;
    }
    vox_emit_voxels_batch(buffer, height);
    vox_log(VOX_LOG_INFO, "{script_name}: estrutura gerada");
}

VOX_EXPORT(mod_on_event)
void mod_on_event(
    uint32_t event_kind,
    int32_t x,
    int32_t y,
    int32_t z,
    uint32_t old_block_id,
    uint32_t new_block_id
) {
    (void)old_block_id;
    (void)new_block_id;
    if (event_kind == VOX_EVENT_VOXEL_BROKEN) {
        vox_set_world_voxel(x, y + 1, z, 0);
    }
}
"#
        .replace("{script_name}", script_name),
        ScriptLanguage::Rust => r#"#[repr(C)]
#[derive(Clone, Copy)]
pub struct EmittedVoxel {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block_id: u16,
    pub padding: u16,
}

#[link(wasm_import_module = "env")]
extern "C" {
    fn host_palette_block(key_ptr: *const u8, key_len: i32) -> u32;
    fn host_param(key_ptr: *const u8, key_len: i32, default_value: f32) -> f32;
    fn host_emit_voxels_batch(ptr: *const EmittedVoxel, count: i32);
    fn host_set_world_voxel(world_x: i32, world_y: i32, world_z: i32, block_id: u32);
    fn host_log(level: u32, msg_ptr: *const u8, msg_len: i32);
}

fn palette_block(key: &str) -> u16 {
    unsafe { host_palette_block(key.as_ptr(), key.len() as i32) as u16 }
}

fn param(key: &str, default_value: f32) -> f32 {
    unsafe { host_param(key.as_ptr(), key.len() as i32, default_value) }
}

#[no_mangle]
pub extern "C" fn mod_on_generate(
    _seed: u32,
    _rotation_yaw: u32,
    _anchor_x: i32,
    _anchor_y: i32,
    _anchor_z: i32,
) {
    let main_block = palette_block("main");
    if main_block == 0 {
        return;
    }

    let height = (param("height", 6.0) as i32).clamp(1, 32);
    let mut buffer = [EmittedVoxel {
        x: 0,
        y: 0,
        z: 0,
        block_id: 0,
        padding: 0,
    }; 32];

    for y in 0..height {
        buffer[y as usize] = EmittedVoxel {
            x: 0,
            y,
            z: 0,
            block_id: main_block,
            padding: 0,
        };
    }

    unsafe {
        host_emit_voxels_batch(buffer.as_ptr(), height);
        let message = "{script_name}: estrutura gerada";
        host_log(0, message.as_ptr(), message.len() as i32);
    }
}

#[no_mangle]
pub extern "C" fn mod_on_event(
    event_kind: u32,
    x: i32,
    y: i32,
    z: i32,
    _old_block_id: u32,
    _new_block_id: u32,
) {
    if event_kind == 1 {
        unsafe { host_set_world_voxel(x, y + 1, z, 0) };
    }
}
"#
        .replace("{script_name}", script_name),
    }
}

pub fn inspect_wasm_exports(bytes: &[u8]) -> Result<WasmExportSummary, String> {
    if !has_wasm_magic(bytes) {
        return Err("Binario .wasm invalido: magic \\0asm ausente.".to_string());
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != 1 {
        return Err(format!("Versao Wasm nao suportada: {}", version));
    }

    let mut offset = 8usize;
    let mut exports = Vec::new();

    while offset < bytes.len() {
        let section_id = bytes[offset];
        offset += 1;
        let section_size = read_leb128_u32(bytes, &mut offset)? as usize;
        let section_end = offset
            .checked_add(section_size)
            .ok_or_else(|| "Overflow no tamanho de secao Wasm".to_string())?;
        if section_end > bytes.len() {
            return Err("Secao Wasm truncada".to_string());
        }

        if section_id == 7 {
            let mut cursor = offset;
            let count = read_leb128_u32(bytes, &mut cursor)?;
            for _ in 0..count {
                let name_len = read_leb128_u32(bytes, &mut cursor)? as usize;
                let name_end = cursor
                    .checked_add(name_len)
                    .ok_or_else(|| "Overflow em nome de export Wasm".to_string())?;
                if name_end > section_end {
                    return Err("Nome de export Wasm truncado".to_string());
                }
                let export_name = std::str::from_utf8(&bytes[cursor..name_end])
                    .map_err(|_| "Export Wasm com UTF-8 invalido".to_string())?
                    .to_string();
                cursor = name_end;
                if cursor >= section_end {
                    return Err("Tipo de export Wasm truncado".to_string());
                }
                cursor += 1;
                let _export_index = read_leb128_u32(bytes, &mut cursor)?;
                exports.push(export_name);
            }
        }
        offset = section_end;
    }

    let has_memory = exports.iter().any(|name| name == "memory");
    let has_on_generate = exports.iter().any(|name| name == "mod_on_generate");
    let has_on_event = exports.iter().any(|name| name == "mod_on_event");
    let has_on_unload = exports.iter().any(|name| name == "mod_on_unload");

    Ok(WasmExportSummary {
        has_memory,
        has_on_generate,
        has_on_event,
        has_on_unload,
        exports,
    })
}

pub fn compile_script_to_wasm(
    language: ScriptLanguage,
    name: &str,
    source: &str,
) -> CompileScriptResult {
    let build_id = TEMP_BUILD_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_dir = std::env::temp_dir().join(format!(
        "vox_mod_studio_wasm_{}_{}",
        std::process::id(),
        build_id
    ));
    if let Err(error) = std::fs::create_dir_all(&temp_dir) {
        return CompileScriptResult {
            wasm_bytes: None,
            export_summary: None,
            log: format!("Falha ao criar diretorio temporario: {}", error),
            success: false,
        };
    }

    let result = match language {
        ScriptLanguage::C => compile_c_script(&temp_dir, name, source),
        ScriptLanguage::Rust => compile_rust_script(&temp_dir, name, source),
    };

    let _ = std::fs::remove_dir_all(&temp_dir);
    result
}

fn compile_c_script(temp_dir: &Path, name: &str, source: &str) -> CompileScriptResult {
    let header_path = temp_dir.join("vox_mod_sdk.h");
    let source_path = temp_dir.join(format!("{}.c", sanitize_stem(name)));
    let output_path = temp_dir.join(format!("{}.wasm", sanitize_stem(name)));

    if let Err(error) = std::fs::write(&header_path, VOX_MOD_SDK_C_HEADER) {
        return CompileScriptResult {
            wasm_bytes: None,
            export_summary: None,
            log: format!("Falha ao gravar vox_mod_sdk.h: {}", error),
            success: false,
        };
    }
    if let Err(error) = std::fs::write(&source_path, source) {
        return CompileScriptResult {
            wasm_bytes: None,
            export_summary: None,
            log: format!("Falha ao gravar fonte C: {}", error),
            success: false,
        };
    }

    let clang_exe = locate_tool("clang", &["D:\\Dev\\tools\\mingw64\\bin\\clang.exe"]);
    let output = Command::new(&clang_exe)
        .arg("--target=wasm32-unknown-unknown")
        .arg("-nostdlib")
        .arg("-Wl,--no-entry")
        .arg("-Wl,--export-dynamic")
        .arg("-Wl,--allow-undefined")
        .arg("-O2")
        .arg("-I")
        .arg(temp_dir)
        .arg(&source_path)
        .arg("-o")
        .arg(&output_path)
        .output();

    finalize_compiler_output("clang", output, &output_path, false)
}

fn compile_rust_script(temp_dir: &Path, name: &str, source: &str) -> CompileScriptResult {
    let source_path = temp_dir.join(format!("{}.rs", sanitize_stem(name)));
    let output_path = temp_dir.join(format!("{}.wasm", sanitize_stem(name)));

    if let Err(error) = std::fs::write(&source_path, source) {
        return CompileScriptResult {
            wasm_bytes: None,
            export_summary: None,
            log: format!("Falha ao gravar fonte Rust: {}", error),
            success: false,
        };
    }

    let mut fallbacks = Vec::new();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        fallbacks.push(format!("{}\\.cargo\\bin\\rustc.exe", profile));
    }
    let fallback_refs: Vec<&str> = fallbacks.iter().map(String::as_str).collect();
    let rustc_exe = locate_tool("rustc", &fallback_refs);

    let output = Command::new(&rustc_exe)
        .arg("--edition")
        .arg("2021")
        .arg("--target")
        .arg("wasm32-unknown-unknown")
        .arg("--crate-type")
        .arg("cdylib")
        .arg("-C")
        .arg("opt-level=2")
        .arg(&source_path)
        .arg("-o")
        .arg(&output_path)
        .output();

    finalize_compiler_output("rustc", output, &output_path, true)
}

fn finalize_compiler_output(
    tool_label: &str,
    output_result: std::io::Result<std::process::Output>,
    output_path: &Path,
    is_rust: bool,
) -> CompileScriptResult {
    let output = match output_result {
        Ok(output) => output,
        Err(error) => {
            return CompileScriptResult {
                wasm_bytes: None,
                export_summary: None,
                log: format!("Nao foi possivel executar '{}': {}", tool_label, error),
                success: false,
            };
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let mut combined_log = String::new();
    if !stdout.trim().is_empty() {
        combined_log.push_str(stdout.trim());
        combined_log.push('\n');
    }
    if !stderr.trim().is_empty() {
        combined_log.push_str(stderr.trim());
        combined_log.push('\n');
    }

    if !output.status.success() {
        if is_rust && combined_log.contains("wasm32-unknown-unknown") {
            combined_log.push_str(
                "\nDica: instale o target Wasm executando:\n  rustup target add wasm32-unknown-unknown\n",
            );
        }
        if combined_log.trim().is_empty() {
            combined_log = format!(
                "{} falhou com codigo {:?}.",
                tool_label,
                output.status.code()
            );
        }
        return CompileScriptResult {
            wasm_bytes: None,
            export_summary: None,
            log: combined_log,
            success: false,
        };
    }

    let wasm_bytes = match std::fs::read(output_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            return CompileScriptResult {
                wasm_bytes: None,
                export_summary: None,
                log: format!("Compilacao concluiu mas falha ao ler .wasm: {}", error),
                success: false,
            };
        }
    };

    match inspect_wasm_exports(&wasm_bytes) {
        Ok(summary) => {
            if !summary.has_memory {
                combined_log
                    .push_str("ERRO: o .wasm compilado nao exporta memoria linear 'memory'.\n");
                return CompileScriptResult {
                    wasm_bytes: None,
                    export_summary: Some(summary),
                    log: combined_log,
                    success: false,
                };
            }
            combined_log.push_str(&format!(
                "Compilacao OK ({} bytes). Exports: {}\n",
                wasm_bytes.len(),
                summary.exports.join(", ")
            ));
            CompileScriptResult {
                wasm_bytes: Some(wasm_bytes),
                export_summary: Some(summary),
                log: combined_log,
                success: true,
            }
        }
        Err(error) => {
            combined_log.push_str(&format!("Falha ao inspecionar .wasm: {}\n", error));
            CompileScriptResult {
                wasm_bytes: None,
                export_summary: None,
                log: combined_log,
                success: false,
            }
        }
    }
}

fn locate_tool(default_name: &str, fallbacks: &[&str]) -> PathBuf {
    for candidate in fallbacks {
        let path = PathBuf::from(candidate);
        if path.exists() {
            return path;
        }
    }
    PathBuf::from(default_name)
}

fn sanitize_stem(name: &str) -> String {
    let filtered: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if filtered.is_empty() {
        "script".to_string()
    } else {
        filtered
    }
}

fn read_leb128_u32(bytes: &[u8], offset: &mut usize) -> Result<u32, String> {
    let mut result = 0u32;
    let mut shift = 0u32;
    loop {
        if *offset >= bytes.len() {
            return Err("LEB128 truncado no binario Wasm".to_string());
        }
        let byte = bytes[*offset];
        *offset += 1;
        result |= ((byte & 0x7F) as u32) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 35 {
            return Err("LEB128 invalido no binario Wasm".to_string());
        }
    }
}

pub fn starter_ecs_template(language: ScriptLanguage, script_name: &str) -> String {
    match language {
        ScriptLanguage::C => format!(
            r#"#include "vox_ecs_sdk.h"

static uint8_t SCRATCH[4096] __attribute__((aligned(16)));
static uint8_t CMD[4096] __attribute__((aligned(8)));
static uint8_t EVENT[4096] __attribute__((aligned(8)));
static VoxFrameHeader FRAME;

VOX_ECS_EXPORT(mod_abi_version) uint32_t mod_abi_version(void) {{ return VOX_ECS_ABI_VERSION; }}
VOX_ECS_EXPORT(mod_scratch_ptr) uint32_t mod_scratch_ptr(void) {{ return (uint32_t)(uintptr_t)SCRATCH; }}
VOX_ECS_EXPORT(mod_scratch_cap) uint32_t mod_scratch_cap(void) {{ return sizeof(SCRATCH); }}
VOX_ECS_EXPORT(mod_cmd_ptr) uint32_t mod_cmd_ptr(void) {{ return (uint32_t)(uintptr_t)CMD; }}
VOX_ECS_EXPORT(mod_cmd_cap) uint32_t mod_cmd_cap(void) {{ return sizeof(CMD); }}
VOX_ECS_EXPORT(mod_event_ptr) uint32_t mod_event_ptr(void) {{ return (uint32_t)(uintptr_t)EVENT; }}
VOX_ECS_EXPORT(mod_event_cap) uint32_t mod_event_cap(void) {{ return sizeof(EVENT); }}
VOX_ECS_EXPORT(mod_frame_ptr) uint32_t mod_frame_ptr(void) {{ return (uint32_t)(uintptr_t)&FRAME; }}

VOX_ECS_EXPORT(mod_init) void mod_init(void) {{
    vox_register_system(0, VOX_STAGE_FIXED_SLOW, 30, 0, 0, 0, 0, 0, 0);
    vox_log_message(0, "{script_name}: ECS C carregado", {len});
}}

VOX_ECS_EXPORT(mod_run_system) uint32_t mod_run_system(uint32_t system_id, uint32_t batch_ptr) {{
    (void)system_id;
    (void)batch_ptr;
    return 0;
}}
"#,
            script_name = script_name,
            len = script_name.len() + 17
        ),
        ScriptLanguage::Rust => format!(
            r#"use vox_mod_sdk::{{App, Commands, Component, Pod, Query, Res, Stage, Time, WorldInfo, Zeroable, export_mod, log}};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Component)]
#[component(name = "meu_mod:{script_name}")]
pub struct CustomState {{
    pub counter: i32,
    pub active: u32,
}}

fn tick_system(
    mut query: Query<'_, &'static mut CustomState>,
    _commands: Commands,
    _time: Res<Time>,
    _world: Res<WorldInfo>,
) {{
    for state in query.iter_mut() {{
        if state.active != 0 {{
            state.counter += 1;
        }}
    }}
}}

fn init(app: &mut App) {{
    app.register_component::<CustomState>();
    app.add_system(Stage::FixedSlow, tick_system);
    log::info("{script_name}: modulo ECS Rust inicializado");
}}

export_mod!(init);
"#,
            script_name = script_name
        ),
    }
}

pub fn compile_ecs_script_to_wasm(
    language: ScriptLanguage,
    script_name: &str,
    source: &str,
) -> CompileScriptResult {
    let build_id = TEMP_BUILD_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_dir = std::env::temp_dir().join(format!("vox_ecs_wasm_{}_{}", std::process::id(), build_id));
    if let Err(err) = std::fs::create_dir_all(&temp_dir) {
        return CompileScriptResult {
            wasm_bytes: None,
            export_summary: None,
            log: format!("Falha ao criar diretorio temporario: {err}"),
            success: false,
        };
    }

    let result = match language {
        ScriptLanguage::C => {
            let header_path = temp_dir.join("vox_ecs_sdk.h");
            let source_path = temp_dir.join(format!("{}.c", script_name));
            let wasm_path = temp_dir.join(format!("{}.wasm", script_name));
            let _ = std::fs::write(&header_path, include_str!("../../../sdk/c/vox_ecs_sdk.h"));
            if let Err(err) = std::fs::write(&source_path, source) {
                CompileScriptResult {
                    wasm_bytes: None,
                    export_summary: None,
                    log: format!("Falha ao gravar fonte C: {err}"),
                    success: false,
                }
            } else {
                let out = Command::new("clang")
                    .arg("--target=wasm32-unknown-unknown")
                    .arg("-nostdlib")
                    .arg("-O2")
                    .arg("-I")
                    .arg(&temp_dir)
                    .arg("-Wl,--no-entry")
                    .arg("-o")
                    .arg(&wasm_path)
                    .arg(&source_path)
                    .output();
                match out {
                    Ok(output) if output.status.success() => {
                        let bytes = std::fs::read(&wasm_path).ok();
                        let summary = bytes.as_deref().and_then(|b| inspect_wasm_exports(b).ok());
                        let valid = bytes.as_deref().is_some_and(has_wasm_magic);
                        CompileScriptResult {
                            wasm_bytes: if valid { bytes } else { None },
                            export_summary: summary,
                            log: if valid {
                                "Compilacao ECS C -> wasm32 concluida com sucesso.".to_string()
                            } else {
                                "Saida .wasm invalida.".to_string()
                            },
                            success: valid,
                        }
                    }
                    Ok(output) => CompileScriptResult {
                        wasm_bytes: None,
                        export_summary: None,
                        log: String::from_utf8_lossy(&output.stderr).into_owned(),
                        success: false,
                    },
                    Err(err) => CompileScriptResult {
                        wasm_bytes: None,
                        export_summary: None,
                        log: format!("Falha ao executar clang: {err}"),
                        success: false,
                    },
                }
            }
        }
        ScriptLanguage::Rust => {
            let sdk_path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/vox-mod-sdk")
                .to_string_lossy()
                .replace('\\', "/");
            let src_dir = temp_dir.join("src");
            let _ = std::fs::create_dir_all(&src_dir);
            let _ = std::fs::write(src_dir.join("lib.rs"), source);
            let cargo_toml = format!(
                "[package]\nname = \"vox_ecs_tmp\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\nvox-mod-sdk = {{ path = \"{}\" }}\nbytemuck = {{ version = \"1.19\", features = [\"derive\"] }}\n",
                sdk_path
            );
            let _ = std::fs::write(temp_dir.join("Cargo.toml"), cargo_toml);
            let out = Command::new("cargo")
                .arg("build")
                .arg("--manifest-path")
                .arg(temp_dir.join("Cargo.toml"))
                .arg("--target")
                .arg("wasm32-unknown-unknown")
                .arg("--release")
                .output();
            match out {
                Ok(output) if output.status.success() => {
                    let wasm_path = temp_dir
                        .join("target")
                        .join("wasm32-unknown-unknown")
                        .join("release")
                        .join("vox_ecs_tmp.wasm");
                    let bytes = std::fs::read(&wasm_path).ok();
                    let summary = bytes.as_deref().and_then(|b| inspect_wasm_exports(b).ok());
                    let valid = bytes.as_deref().is_some_and(has_wasm_magic);
                    CompileScriptResult {
                        wasm_bytes: if valid { bytes } else { None },
                        export_summary: summary,
                        log: if valid {
                            "Compilacao ECS Rust -> wasm32 concluida com sucesso.".to_string()
                        } else {
                            "Saida .wasm invalida.".to_string()
                        },
                        success: valid,
                    }
                }
                Ok(output) => CompileScriptResult {
                    wasm_bytes: None,
                    export_summary: None,
                    log: String::from_utf8_lossy(&output.stderr).into_owned(),
                    success: false,
                },
                Err(err) => CompileScriptResult {
                    wasm_bytes: None,
                    export_summary: None,
                    log: format!("Falha ao executar cargo: {err}"),
                    success: false,
                },
            }
        }
    };

    let _ = std::fs::remove_dir_all(&temp_dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compile_c_starter_template_to_wasm() {
        let source = starter_template(ScriptLanguage::C, "crystal_pillar");
        assert!(source.contains("\n    uint16_t main_block"));
        let result = compile_script_to_wasm(ScriptLanguage::C, "crystal_pillar", &source);
        assert!(result.success, "falha clang C->wasm: {}", result.log);
        let summary = result.export_summary.expect("resumo de exports");
        assert!(summary.has_memory);
        assert!(summary.has_on_generate);
        assert!(summary.has_on_event);
        assert!(result.wasm_bytes.unwrap().len() > 8);
    }

    #[test]
    fn compile_rust_starter_template_to_wasm() {
        let source = starter_template(ScriptLanguage::Rust, "crystal_pillar");
        assert!(source.contains("\n    let main_block"));
        let result = compile_script_to_wasm(ScriptLanguage::Rust, "crystal_pillar", &source);
        assert!(result.success, "falha rustc Rust->wasm: {}", result.log);
        let summary = result.export_summary.expect("resumo de exports");
        assert!(summary.has_memory);
        assert!(summary.has_on_generate);
        assert!(summary.has_on_event);
        assert!(result.wasm_bytes.unwrap().len() > 8);
    }
}
