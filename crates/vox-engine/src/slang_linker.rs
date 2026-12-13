use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use thiserror::Error;
use tracing::info;
use vox_framegraph::reflect_spirv;
use vox_vpack::fnv1a_64;

use crate::voxel_assets::VoxelAssets;
use crate::voxel_types::{DESCRIPTOR_SET_BINDING_COUNT, PUSH_CONSTANTS_SIZE};

const ENGINE_WORLDGEN_BASE_FILES: &[&str] = &[
    "common.slang",
    "worldgen_api.slang",
    "worldgen_chunk.slang",
    "worldgen_lod.slang",
    "worldgen_probe.slang",
    "lib/constants.slang",
    "lib/gpu_types.slang",
    "lib/bindings.slang",
    "lib/voxel_grid.slang",
    "lib/culling.slang",
    "lib/gbuffer_guides.slang",
    "lib/FastNoiseLite.slang",
];

#[derive(Clone, Debug)]
pub struct WorldgenLinkOutput {
    pub spirv_bytes: Vec<u8>,
    pub biome_generator_ids: Vec<u32>,
    pub cache_hit: bool,
    pub content_hash: u64,
    pub has_dynamic_dispatch: bool,
}

#[derive(Debug, Error)]
pub enum SlangLinkError {
    #[error("slangc nao encontrado (verifique bin/slangc.exe, VULKAN_SDK ou PATH)")]
    SlangcNotFound,
    #[error("diretorio base de shaders worldgen nao encontrado a partir de '{0}'")]
    BaseShadersNotFound(String),
    #[error("nenhum modulo Slang de worldgen presente no .vpack")]
    NoWorldgenModules,
    #[error("pipeline de worldgen nao definido no .vpack")]
    MissingPipelineName,
    #[error("falha de IO no linker Slang: {0}")]
    Io(#[from] std::io::Error),
    #[error("falha ao linkar shaders worldgen via slangc:\n{0}")]
    CompileFailed(String),
    #[error("SPIR-V de worldgen rejeitado pela reflexao: {0}")]
    ReflectionFailed(String),
}

pub fn link_worldgen_shaders(
    shader_dir: &Path,
    assets: &VoxelAssets,
) -> Result<WorldgenLinkOutput, SlangLinkError> {
    let _zone = vox_tracy::zone_span("slang_link_worldgen");
    if assets.worldgen_modules.is_empty() {
        return Err(SlangLinkError::NoWorldgenModules);
    }
    let pipeline_struct = unqualified_type_name(&assets.worldgen_config.pipeline_name);
    if pipeline_struct.is_empty() {
        return Err(SlangLinkError::MissingPipelineName);
    }
    let default_generator = unqualified_type_name(&assets.worldgen_config.default_biome_generator);

    let (unique_generators, biome_generator_ids) =
        resolve_conformance_table(&assets.biome_generators, default_generator);
    if unique_generators.is_empty() {
        return Err(SlangLinkError::MissingPipelineName);
    }
    let has_dynamic_dispatch = unique_generators.len() > 1;
    let single_generator = unique_generators[0].clone();

    let base_shader_dir = resolve_base_shader_dir(shader_dir)?;
    let slangc_path = resolve_slangc_path(shader_dir)?;
    let slangc_version = query_slangc_version(&slangc_path);

    let shader_debug = shader_debug_enabled();
    let content_hash = compute_link_hash(
        &slangc_version,
        shader_debug,
        &base_shader_dir,
        assets,
        pipeline_struct,
        &unique_generators,
    )?;

    let cache_dir = shader_dir.join("cache").join("worldgen");
    let cache_path = cache_dir.join(format!("worldgen_{:016x}.spv", content_hash));
    if let Ok(cached_bytes) = fs::read(&cache_path)
        && validate_worldgen_spirv(&cached_bytes).is_ok()
    {
        info!(
            "Slang worldgen cache HIT: '{}' ({} bytes, dynamic_dispatch={})",
            cache_path.display(),
            cached_bytes.len(),
            has_dynamic_dispatch
        );
        return Ok(WorldgenLinkOutput {
            spirv_bytes: cached_bytes,
            biome_generator_ids,
            cache_hit: true,
            content_hash,
            has_dynamic_dispatch,
        });
    }

    let work_dir = env::temp_dir().join(format!(
        "vox_slang_link_{}_{:016x}",
        std::process::id(),
        content_hash
    ));
    let _ = fs::remove_dir_all(&work_dir);
    fs::create_dir_all(&work_dir)?;

    let mut config_source = String::from("import worldgen_api;\n");
    for module in &assets.worldgen_modules {
        let mod_file = work_dir.join(format!("{}.slang", module.module_name));
        fs::write(&mod_file, module.slang_source.as_bytes())?;
        config_source.push_str(&format!("import {};\n", module.module_name));
    }
    config_source.push_str(&format!(
        "\nexport struct ActiveWorldPipeline : IWorldPipeline = {};\n",
        pipeline_struct
    ));
    config_source.push_str(&format!(
        "export static const bool HAS_DYNAMIC_BIOME_DISPATCH = {};\n",
        if has_dynamic_dispatch {
            "true"
        } else {
            "false"
        }
    ));
    config_source.push_str(&format!(
        "export struct SingleBiomeGenerator : IBiomeGenerator = {};\n",
        single_generator
    ));

    let config_file = work_dir.join("worldgen_link_config.slang");
    fs::write(&config_file, config_source.as_bytes())?;
    let output_spv = work_dir.join("worldgen_linked.spv");

    let mut command = Command::new(&slangc_path);
    command
        .arg(base_shader_dir.join("worldgen_chunk.slang"))
        .arg(base_shader_dir.join("worldgen_lod.slang"))
        .arg(base_shader_dir.join("worldgen_probe.slang"))
        .arg(&config_file)
        .arg("-I")
        .arg(&base_shader_dir)
        .arg("-I")
        .arg(&work_dir)
        .arg("-target")
        .arg("spirv")
        .arg("-profile")
        .arg("spirv_1_6");
    if shader_debug {
        command.arg("-g2").arg("-O0");
    } else {
        command.arg("-O3");
    }
    command
        .arg("-emit-spirv-directly")
        .arg("-entry")
        .arg("worldgen_columns_2d")
        .arg("-entry")
        .arg("generate_voxels")
        .arg("-entry")
        .arg("lod_generate")
        .arg("-entry")
        .arg("probe_worldgen_columns");

    if has_dynamic_dispatch {
        for (conformance_id, struct_name) in unique_generators.iter().enumerate() {
            command.arg("-conformance").arg(format!(
                "{}:IBiomeGenerator={}",
                struct_name, conformance_id
            ));
        }
    }
    command.arg("-o").arg(&output_spv);

    let output = command.output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let _ = fs::remove_dir_all(&work_dir);
        return Err(SlangLinkError::CompileFailed(format!(
            "{}{}",
            stdout, stderr
        )));
    }

    let spirv_bytes = fs::read(&output_spv)?;
    let _ = fs::remove_dir_all(&work_dir);

    validate_worldgen_spirv(&spirv_bytes)?;

    if fs::create_dir_all(&cache_dir).is_ok() {
        let _ = fs::write(&cache_path, &spirv_bytes);
    }

    info!(
        "Slang worldgen linkado: {} modulos, {} geradores (dynamic_dispatch={}), {} bytes -> '{}'",
        assets.worldgen_modules.len(),
        unique_generators.len(),
        has_dynamic_dispatch,
        spirv_bytes.len(),
        cache_path.display()
    );

    Ok(WorldgenLinkOutput {
        spirv_bytes,
        biome_generator_ids,
        cache_hit: false,
        content_hash,
        has_dynamic_dispatch,
    })
}

fn unqualified_type_name(canonical: &str) -> &str {
    let trimmed = canonical.trim();
    match trimmed.rsplit_once(':') {
        Some((_, short_name)) => short_name.trim(),
        None => trimmed,
    }
}

fn resolve_conformance_table(
    biome_generators: &[String],
    default_generator: &str,
) -> (Vec<String>, Vec<u32>) {
    let mut unique: Vec<String> = Vec::new();
    let mut index_map: HashMap<String, u32> = HashMap::new();
    if !default_generator.is_empty() {
        index_map.insert(default_generator.to_owned(), 0);
        unique.push(default_generator.to_owned());
    }
    let mut ids = Vec::with_capacity(biome_generators.len());
    for entry in biome_generators {
        let short = unqualified_type_name(entry);
        let resolved = if short.is_empty() {
            default_generator
        } else {
            short
        };
        let id = if let Some(&existing) = index_map.get(resolved) {
            existing
        } else {
            let next_id = unique.len() as u32;
            unique.push(resolved.to_owned());
            index_map.insert(resolved.to_owned(), next_id);
            next_id
        };
        ids.push(id);
    }
    (unique, ids)
}

fn resolve_base_shader_dir(shader_dir: &Path) -> Result<PathBuf, SlangLinkError> {
    let candidates = [
        shader_dir.join("shaders"),
        shader_dir.to_path_buf(),
        shader_dir.join("../src/assets/shaders"),
        PathBuf::from("src/assets/shaders"),
    ];
    for candidate in candidates {
        if candidate.join("worldgen_api.slang").is_file()
            && candidate.join("worldgen_chunk.slang").is_file()
        {
            return Ok(candidate);
        }
    }
    Err(SlangLinkError::BaseShadersNotFound(
        shader_dir.display().to_string(),
    ))
}

fn resolve_slangc_path(shader_dir: &Path) -> Result<PathBuf, SlangLinkError> {
    let local_bin = shader_dir.join("slangc.exe");
    if local_bin.is_file() {
        return Ok(local_bin);
    }
    if let Ok(vulkan_sdk) = env::var("VULKAN_SDK") {
        let sdk_bin = Path::new(&vulkan_sdk).join("Bin").join("slangc.exe");
        if sdk_bin.is_file() {
            return Ok(sdk_bin);
        }
    }
    if Command::new("slangc").arg("-v").output().is_ok() {
        return Ok(PathBuf::from("slangc"));
    }
    Err(SlangLinkError::SlangcNotFound)
}

fn query_slangc_version(slangc_path: &Path) -> String {
    Command::new(slangc_path)
        .arg("-v")
        .output()
        .map(|out| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            )
        })
        .unwrap_or_default()
}

fn shader_debug_enabled() -> bool {
    env::var("VOX_SHADER_DEBUG")
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

fn compute_link_hash(
    slangc_version: &str,
    shader_debug: bool,
    base_shader_dir: &Path,
    assets: &VoxelAssets,
    pipeline_struct: &str,
    unique_generators: &[String],
) -> Result<u64, SlangLinkError> {
    let mut payload = Vec::with_capacity(64 * 1024);
    payload.extend_from_slice(slangc_version.as_bytes());
    payload.push(0);
    payload.extend_from_slice(if shader_debug {
        b"shader_opt:g2-O0"
    } else {
        b"shader_opt:O3"
    });
    payload.push(0);
    payload.extend_from_slice(pipeline_struct.as_bytes());
    payload.push(0);
    for gen_name in unique_generators {
        payload.extend_from_slice(gen_name.as_bytes());
        payload.push(0);
    }
    for rel_path in ENGINE_WORLDGEN_BASE_FILES {
        let file_bytes = fs::read(base_shader_dir.join(rel_path))?;
        payload.extend_from_slice(rel_path.as_bytes());
        payload.push(0);
        payload.extend_from_slice(&file_bytes);
    }
    for module in &assets.worldgen_modules {
        payload.extend_from_slice(module.module_name.as_bytes());
        payload.push(0);
        payload.extend_from_slice(module.slang_source.as_bytes());
    }
    Ok(fnv1a_64(&payload))
}

fn validate_worldgen_spirv(spirv_bytes: &[u8]) -> Result<(), SlangLinkError> {
    let summary = reflect_spirv(spirv_bytes)
        .map_err(|err| SlangLinkError::ReflectionFailed(err.to_string()))?;
    for binding in &summary.bindings {
        if binding.set != 0 || (binding.binding as usize) >= DESCRIPTOR_SET_BINDING_COUNT {
            return Err(SlangLinkError::ReflectionFailed(format!(
                "binding nao autorizado set={} binding={} (max set=0, binding<{})",
                binding.set, binding.binding, DESCRIPTOR_SET_BINDING_COUNT
            )));
        }
    }
    if summary.push_constant_size > PUSH_CONSTANTS_SIZE {
        return Err(SlangLinkError::ReflectionFailed(format!(
            "push_constant_size={} excede limite {}",
            summary.push_constant_size, PUSH_CONSTANTS_SIZE
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voxel_types::{VpackWorldgenConfig, VpackWorldgenModule};

    fn core_worldgen_assets() -> VoxelAssets {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let layered = fs::read_to_string(repo_root.join("mods/core/worldgen/layered_biome.slang"))
            .expect("layered_biome.slang");
        let climate =
            fs::read_to_string(repo_root.join("mods/core/worldgen/climate_pipeline.slang"))
                .expect("climate_pipeline.slang");

        VoxelAssets {
            worldgen_modules: vec![
                VpackWorldgenModule {
                    module_name: "mod_core_layered_biome".to_owned(),
                    slang_source: layered,
                },
                VpackWorldgenModule {
                    module_name: "mod_core_climate_pipeline".to_owned(),
                    slang_source: climate,
                },
            ],
            worldgen_config: VpackWorldgenConfig {
                pipeline_name: "core:CoreClimatePipeline".to_owned(),
                default_biome_generator: "core:CoreLayeredBiomeGen".to_owned(),
            },
            biome_generators: vec![
                "core:CoreLayeredBiomeGen".to_owned(),
                "core:CoreLayeredBiomeGen".to_owned(),
            ],
            ..Default::default()
        }
    }

    fn assert_spirv_val(spirv_bytes: &[u8]) {
        let temp_file = env::temp_dir().join(format!(
            "vox_spirv_val_{}_{}.spv",
            std::process::id(),
            fnv1a_64(spirv_bytes)
        ));
        fs::write(&temp_file, spirv_bytes).expect("write temp spv");
        let output = Command::new("spirv-val")
            .arg("--target-env")
            .arg("vulkan1.4")
            .arg(&temp_file)
            .output()
            .expect("executar spirv-val");
        let _ = fs::remove_file(&temp_file);
        assert!(
            output.status.success(),
            "spirv-val falhou:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn link_core_worldgen_single_generator_and_cache_hit() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let test_dir = env::temp_dir().join(format!("vox_wg_cache_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).unwrap();
        let shaders_dst = test_dir.join("shaders");
        let shaders_src = repo_root.join("src/assets/shaders");
        fs::create_dir_all(shaders_dst.join("lib")).unwrap();
        for rel in ENGINE_WORLDGEN_BASE_FILES {
            fs::copy(shaders_src.join(rel), shaders_dst.join(rel)).unwrap();
        }

        let assets = core_worldgen_assets();
        let first = link_worldgen_shaders(&test_dir, &assets).expect("link core worldgen");
        assert!(!first.cache_hit);
        assert!(!first.has_dynamic_dispatch);
        assert_eq!(first.biome_generator_ids, vec![0, 0]);
        assert_spirv_val(&first.spirv_bytes);

        let second = link_worldgen_shaders(&test_dir, &assets).expect("cache hit");
        assert!(second.cache_hit);
        assert_eq!(first.content_hash, second.content_hash);
        assert_eq!(first.spirv_bytes, second.spirv_bytes);

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn link_custom_biome_generator_with_dynamic_dispatch_and_bda_params() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut assets = core_worldgen_assets();
        assets.worldgen_modules.push(VpackWorldgenModule {
            module_name: "mod_test_plateau".to_owned(),
            slang_source: r#"
import worldgen_api;

public struct TestPlateauBiomeGen : IBiomeGenerator {
    public float sample_height(BiomeDefinition definition, uint biome_index, uint seed, float2 sample_position) {
        float bonus = 0.0;
        if (definition.custom_params_size >= 4u && definition.custom_params_address != 0ull) {
            float* params = (float*)definition.custom_params_address;
            bonus = params[0];
        }
        return definition.altura_base + bonus;
    }

    public uint sample_block(BiomeDefinition definition, ColumnSample column, int3 voxel_world_position, uint seed) {
        if (voxel_world_position.y <= int(column.height)) {
            return definition.bloco_superficie;
        }
        return 0u;
    }
};
"#
            .to_owned(),
        });
        assets.biome_generators = vec![
            "core:CoreLayeredBiomeGen".to_owned(),
            "test:TestPlateauBiomeGen".to_owned(),
        ];

        let linked = link_worldgen_shaders(&repo_root.join("src/assets/shaders"), &assets)
            .expect("link custom biome generator");
        assert!(linked.has_dynamic_dispatch);
        assert_eq!(linked.biome_generator_ids, vec![0, 1]);
        assert_spirv_val(&linked.spirv_bytes);
    }

    #[test]
    fn link_custom_world_pipeline_override() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut assets = core_worldgen_assets();
        assets.worldgen_modules.push(VpackWorldgenModule {
            module_name: "mod_test_flat_pipeline".to_owned(),
            slang_source: r#"
import worldgen_api;

public struct TestFlatPipeline : IWorldPipeline {
    public void evaluate_column(int world_x, int world_z, out uint out_height, out uint out_biome_index) {
        out_height = 24u;
        out_biome_index = 0u;
    }

    public uint evaluate_block(BiomeDefinition biome, ColumnSample column, int3 voxel_world_position) {
        return voxel_world_position.y <= int(column.height) ? biome.bloco_superficie : 0u;
    }
};
"#
            .to_owned(),
        });
        assets.worldgen_config.pipeline_name = "test:TestFlatPipeline".to_owned();

        let linked = link_worldgen_shaders(&repo_root.join("src/assets/shaders"), &assets)
            .expect("link custom pipeline override");
        assert!(!linked.has_dynamic_dispatch);
        assert_spirv_val(&linked.spirv_bytes);
    }
}
