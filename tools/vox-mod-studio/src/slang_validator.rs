use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::{ModProject, extract_slang_implementations};

static SLANG_VALIDATE_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
pub struct SlangValidationResult {
    pub success: bool,
    pub log: String,
    pub detected_generators: Vec<String>,
    pub detected_pipelines: Vec<String>,
}

pub fn slang_biome_generator_template(struct_name: &str) -> String {
    format!(
        r#"import worldgen_api;

public struct {name} : IBiomeGenerator {{
    public float sample_height(BiomeDefinition definition, uint biome_index, uint seed, float2 sample_position) {{
        float extra_height = 0.0;
        if (definition.custom_params_size >= 4u && definition.custom_params_address != 0ull) {{
            float* params = (float*)definition.custom_params_address;
            extra_height = params[0];
        }}
        float height = definition.altura_base + extra_height;
        for (uint layer_offset = 0; layer_offset < definition.layer_count; layer_offset++) {{
            uint global_layer_index = definition.layer_start + layer_offset;
            BiomeNoiseLayer layer = biome_noise_layers[global_layer_index];
            float noise_value = worldgen_noise_2d(
                int(biome_seed_layer(seed, biome_index, global_layer_index)),
                biome_noise_type(layer.tipo),
                layer.frequencia,
                int(layer.oitavas),
                sample_position
            ) * layer.amplitude;
            height += (layer.operacao == 1u) ? -noise_value : noise_value;
        }}
        return height;
    }}

    public uint sample_block(BiomeDefinition definition, ColumnSample column, int3 voxel_world_position, uint seed) {{
        int subsurface_depth = int(min(definition.profundidade_subsuperficie, 65536u));
        int y = voxel_world_position.y;
        int column_height = int(column.height);
        if (y > column_height) {{
            return 0u;
        }}
        if (y <= column_height - subsurface_depth) {{
            return definition.bloco_profundo;
        }}
        if (y < column_height) {{
            return definition.bloco_subsuperficie;
        }}
        return definition.bloco_superficie;
    }}
}};
"#,
        name = struct_name
    )
}

pub fn slang_world_pipeline_template(struct_name: &str) -> String {
    format!(
        r#"import worldgen_api;

public struct {name} : IWorldPipeline {{
    public void evaluate_column(int world_x, int world_z, out uint out_height, out uint out_biome_index) {{
        BiomeGlobals globals = biome_globals[0];
        float2 sample_position = float2(float(world_x), float(world_z)) + globals.offset_mundial;
        uint biome_index = 0u;
        BiomeDefinition definition = biome_definitions[biome_index];
        IBiomeGenerator generator = resolve_biome_generator(definition.generator_type_id);
        float height = generator.sample_height(definition, biome_index, globals.semente, sample_position);
        out_height = uint(clamp(floor(height + 0.5), 1.0, 32767.0));
        out_biome_index = biome_index;
    }}

    public uint evaluate_block(BiomeDefinition biome, ColumnSample column, int3 voxel_world_position) {{
        BiomeGlobals globals = biome_globals[0];
        IBiomeGenerator generator = resolve_biome_generator(biome.generator_type_id);
        return generator.sample_block(biome, column, voxel_world_position, globals.semente);
    }}
}};
"#,
        name = struct_name
    )
}

pub fn validate_worldgen_slang(project: &ModProject) -> SlangValidationResult {
    let mut detected_generators = Vec::new();
    let mut detected_pipelines = Vec::new();
    for script in &project.worldgen_scripts {
        let (gens, pipes) = extract_slang_implementations(&script.source);
        for g in gens {
            if !detected_generators.contains(&g) {
                detected_generators.push(g);
            }
        }
        for p in pipes {
            if !detected_pipelines.contains(&p) {
                detected_pipelines.push(p);
            }
        }
    }

    if project.worldgen_scripts.is_empty() {
        return SlangValidationResult {
            success: false,
            log: "Nenhum script worldgen/*.slang no projeto.".to_string(),
            detected_generators,
            detected_pipelines,
        };
    }

    let Some(slangc_path) = resolve_slangc_path() else {
        return SlangValidationResult {
            success: false,
            log: "slangc nao encontrado (verifique VULKAN_SDK, bin/slangc.exe ou PATH)."
                .to_string(),
            detected_generators,
            detected_pipelines,
        };
    };
    let Some(base_shaders_dir) = resolve_engine_shaders_dir() else {
        return SlangValidationResult {
            success: false,
            log: "Diretorio de shaders base da engine (worldgen_api.slang) nao encontrado."
                .to_string(),
            detected_generators,
            detected_pipelines,
        };
    };

    let build_id = SLANG_VALIDATE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let work_dir = env::temp_dir().join(format!(
        "vox_studio_slang_{}_{}",
        std::process::id(),
        build_id
    ));
    let _ = fs::remove_dir_all(&work_dir);
    if let Err(err) = fs::create_dir_all(&work_dir) {
        return SlangValidationResult {
            success: false,
            log: format!("Falha ao criar diretorio temporario: {}", err),
            detected_generators,
            detected_pipelines,
        };
    }

    let mut config_source = String::from("import worldgen_api;\n");
    for script in &project.worldgen_scripts {
        let module_name = sanitize_module_name(&project.manifest.id, &script.name);
        let mod_path = work_dir.join(format!("{}.slang", module_name));
        if let Err(err) = fs::write(&mod_path, script.source.as_bytes()) {
            let _ = fs::remove_dir_all(&work_dir);
            return SlangValidationResult {
                success: false,
                log: format!("Falha ao escrever '{}': {}", mod_path.display(), err),
                detected_generators,
                detected_pipelines,
            };
        }
        config_source.push_str(&format!("import {};\n", module_name));
    }

    let configured_pipeline = project
        .manifest
        .worldgen
        .as_ref()
        .and_then(|w| w.pipeline.as_deref())
        .map(unqualified_type_name)
        .filter(|s| !s.is_empty() && detected_pipelines.iter().any(|p| p == s));

    let active_pipeline = if let Some(pipe) = configured_pipeline {
        pipe.to_string()
    } else if let Some(first_pipe) = detected_pipelines.first() {
        first_pipe.clone()
    } else {
        config_source.push_str(
            r#"
public struct StudioStubWorldPipeline : IWorldPipeline {
    public void evaluate_column(int world_x, int world_z, out uint out_height, out uint out_biome_index) {
        BiomeGlobals globals = biome_globals[0];
        BiomeDefinition def = biome_definitions[0];
        IBiomeGenerator gen = resolve_biome_generator(def.generator_type_id);
        float h = gen.sample_height(def, 0u, globals.semente, float2(float(world_x), float(world_z)));
        out_height = uint(clamp(floor(h + 0.5), 1.0, 32767.0));
        out_biome_index = 0u;
    }
    public uint evaluate_block(BiomeDefinition biome, ColumnSample column, int3 voxel_world_position) {
        BiomeGlobals globals = biome_globals[0];
        IBiomeGenerator gen = resolve_biome_generator(biome.generator_type_id);
        return gen.sample_block(biome, column, voxel_world_position, globals.semente);
    }
};
"#,
        );
        "StudioStubWorldPipeline".to_string()
    };

    let mut generators_for_link = detected_generators.clone();
    if generators_for_link.is_empty() {
        config_source.push_str(
            r#"
public struct StudioStubBiomeGen : IBiomeGenerator {
    public float sample_height(BiomeDefinition definition, uint biome_index, uint seed, float2 sample_position) {
        return definition.altura_base;
    }
    public uint sample_block(BiomeDefinition definition, ColumnSample column, int3 voxel_world_position, uint seed) {
        return voxel_world_position.y <= int(column.height) ? definition.bloco_superficie : 0u;
    }
};
"#,
        );
        generators_for_link.push("StudioStubBiomeGen".to_string());
    }

    let has_dynamic = generators_for_link.len() > 1;
    config_source.push_str(&format!(
        "\nexport struct ActiveWorldPipeline : IWorldPipeline = {};\n",
        active_pipeline
    ));
    config_source.push_str(&format!(
        "export static const bool HAS_DYNAMIC_BIOME_DISPATCH = {};\n",
        if has_dynamic { "true" } else { "false" }
    ));
    config_source.push_str(&format!(
        "export struct SingleBiomeGenerator : IBiomeGenerator = {};\n",
        generators_for_link[0]
    ));

    let config_file = work_dir.join("worldgen_link_config.slang");
    let output_spv = work_dir.join("worldgen_validate.spv");
    if let Err(err) = fs::write(&config_file, config_source.as_bytes()) {
        let _ = fs::remove_dir_all(&work_dir);
        return SlangValidationResult {
            success: false,
            log: format!("Falha ao gravar configuracao de linkagem: {}", err),
            detected_generators,
            detected_pipelines,
        };
    }

    let mut command = Command::new(&slangc_path);
    command
        .arg(base_shaders_dir.join("worldgen_chunk.slang"))
        .arg(base_shaders_dir.join("worldgen_lod.slang"))
        .arg(base_shaders_dir.join("worldgen_probe.slang"))
        .arg(base_shaders_dir.join("vegetation_candidates.slang"))
        .arg(&config_file)
        .arg("-I")
        .arg(&base_shaders_dir)
        .arg("-I")
        .arg(&work_dir)
        .arg("-target")
        .arg("spirv")
        .arg("-profile")
        .arg("spirv_1_6")
        .arg("-g2")
        .arg("-O0")
        .arg("-emit-spirv-directly")
        .arg("-entry")
        .arg("generate_voxels")
        .arg("-entry")
        .arg("lod_generate")
        .arg("-entry")
        .arg("probe_worldgen_columns")
        .arg("-entry")
        .arg("vegetation_candidates");

    if has_dynamic {
        for (id, gen_name) in generators_for_link.iter().enumerate() {
            command
                .arg("-conformance")
                .arg(format!("{}:IBiomeGenerator={}", gen_name, id));
        }
    }
    command.arg("-o").arg(&output_spv);

    let output = match command.output() {
        Ok(out) => out,
        Err(err) => {
            let _ = fs::remove_dir_all(&work_dir);
            return SlangValidationResult {
                success: false,
                log: format!("Falha ao executar slangc: {}", err),
                detected_generators,
                detected_pipelines,
            };
        }
    };

    let spv_size = fs::metadata(&output_spv).map(|m| m.len()).unwrap_or(0);
    let _ = fs::remove_dir_all(&work_dir);

    if output.status.success() {
        SlangValidationResult {
            success: true,
            log: format!(
                "Slang OK! SPIR-V linkado ({} bytes) | pipeline={} | geradores={} (dynamic={})",
                spv_size,
                active_pipeline,
                generators_for_link.len(),
                has_dynamic
            ),
            detected_generators,
            detected_pipelines,
        }
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        SlangValidationResult {
            success: false,
            log: format!("{}{}", stdout, stderr),
            detected_generators,
            detected_pipelines,
        }
    }
}

fn sanitize_module_name(mod_id: &str, stem: &str) -> String {
    let raw = format!("mod_{}_{}", mod_id, stem);
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn unqualified_type_name(canonical: &str) -> &str {
    let trimmed = canonical.trim();
    match trimmed.rsplit_once(':') {
        Some((_, short_name)) => short_name.trim(),
        None => trimmed,
    }
}

fn resolve_slangc_path() -> Option<PathBuf> {
    let executable_name = format!("slangc{}", std::env::consts::EXE_SUFFIX);
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let local = dir.join(&executable_name);
        if local.is_file() {
            return Some(local);
        }
    }
    if let Ok(vulkan_sdk) = env::var("VULKAN_SDK") {
        for bin_dir in ["bin", "Bin"] {
            let sdk_bin = Path::new(&vulkan_sdk).join(bin_dir).join(&executable_name);
            if sdk_bin.is_file() {
                return Some(sdk_bin);
            }
        }
    }
    if Command::new("slangc").arg("-v").output().is_ok() {
        return Some(PathBuf::from("slangc"));
    }
    None
}

fn resolve_engine_shaders_dir() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("src/assets/shaders"),
        PathBuf::from("bin/shaders"),
        PathBuf::from("../../src/assets/shaders"),
        PathBuf::from("../../bin/shaders"),
    ];
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("shaders"));
        candidates.push(dir.join("../../src/assets/shaders"));
        candidates.push(dir.join("../../bin/shaders"));
    }
    for candidate in candidates {
        if candidate.join("worldgen_api.slang").is_file()
            && candidate.join("worldgen_chunk.slang").is_file()
        {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::load_mod_directory;
    use crate::model::WorldgenScriptAsset;

    #[test]
    fn validate_core_worldgen_slang_succeeds() {
        let core_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        let project = load_mod_directory(&core_dir).expect("carregar mods/core");
        let result = validate_worldgen_slang(&project);
        assert!(result.success, "falha ao validar core: {}", result.log);
        assert!(
            result
                .detected_generators
                .contains(&"CoreLayeredBiomeGen".to_string())
        );
        assert!(
            result
                .detected_pipelines
                .contains(&"CoreClimatePipeline".to_string())
        );
    }

    #[test]
    fn validate_standalone_custom_biome_generator_template_succeeds() {
        let mut project = ModProject::new_starter();
        project.worldgen_scripts.push(WorldgenScriptAsset {
            name: "plateau_biome".to_string(),
            source: slang_biome_generator_template("PlateauBiomeGen"),
            last_validate_log: String::new(),
            last_validate_ok: None,
        });
        let result = validate_worldgen_slang(&project);
        assert!(result.success, "falha ao validar template: {}", result.log);
        assert!(
            result
                .detected_generators
                .contains(&"PlateauBiomeGen".to_string())
        );
    }
}
