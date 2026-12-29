use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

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
    "worldgen_underground.slang",
    "vegetation_candidates.slang",
    "lib/constants.slang",
    "lib/gpu_types.slang",
    "lib/bindings.slang",
    "lib/voxel_grid.slang",
    "lib/culling.slang",
    "lib/gbuffer_guides.slang",
    "lib/hydrology_table.slang",
    "lib/FastNoiseLite.slang",
];

const WORLDGEN_ENTRY_POINT_COUNT: usize = WorldgenEntryPoint::ALL.len();

static LINK_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorldgenEntryPoint {
    Columns2d,
    GenerateVoxels,
    LodGenerate,
    ProbeColumns,
    VegetationCandidates,
    DecorateUnderground,
    GenerateOres,
}

impl WorldgenEntryPoint {
    pub(crate) const ALL: [Self; 7] = [
        Self::Columns2d,
        Self::GenerateVoxels,
        Self::LodGenerate,
        Self::ProbeColumns,
        Self::VegetationCandidates,
        Self::DecorateUnderground,
        Self::GenerateOres,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Columns2d => "worldgen_columns_2d",
            Self::GenerateVoxels => "generate_voxels",
            Self::LodGenerate => "lod_generate",
            Self::ProbeColumns => "probe_worldgen_columns",
            Self::VegetationCandidates => "vegetation_candidates",
            Self::DecorateUnderground => "decorate_underground",
            Self::GenerateOres => "generate_ores",
        }
    }

    fn source_file(self) -> &'static str {
        match self {
            Self::Columns2d | Self::GenerateVoxels => "worldgen_chunk.slang",
            Self::LodGenerate => "worldgen_lod.slang",
            Self::ProbeColumns => "worldgen_probe.slang",
            Self::VegetationCandidates => "vegetation_candidates.slang",
            Self::DecorateUnderground | Self::GenerateOres => "worldgen_underground.slang",
        }
    }
}

#[derive(Clone, Debug)]
pub struct WorldgenLinkOutput {
    spirv_modules: [Vec<u8>; WORLDGEN_ENTRY_POINT_COUNT],
    pub biome_generator_ids: Vec<u32>,
    pub cache_hit: bool,
    pub content_hash: u64,
    pub has_dynamic_dispatch: bool,
}

impl WorldgenLinkOutput {
    pub(crate) fn spirv(&self, entry_point: WorldgenEntryPoint) -> &[u8] {
        &self.spirv_modules[entry_point as usize]
    }
}

#[derive(Debug, Error)]
pub enum SlangLinkError {
    #[error("slangc nao encontrado (verifique bin/slangc, VULKAN_SDK ou PATH)")]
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
    let cache_paths = WorldgenEntryPoint::ALL.map(|entry_point| {
        cache_dir.join(format!(
            "worldgen_{:016x}_{}.spv",
            content_hash,
            entry_point.name()
        ))
    });
    let mut spirv_modules: [Vec<u8>; WORLDGEN_ENTRY_POINT_COUNT] = Default::default();
    let mut missing_entry_points = Vec::new();
    for entry_point in WorldgenEntryPoint::ALL {
        match fs::read(&cache_paths[entry_point as usize]) {
            Ok(cached_bytes) if validate_worldgen_spirv(&cached_bytes, entry_point).is_ok() => {
                spirv_modules[entry_point as usize] = cached_bytes;
            }
            _ => missing_entry_points.push(entry_point),
        }
    }
    if missing_entry_points.is_empty() {
        info!(
            "Slang worldgen cache HIT: '{}' (hash={:016x}, {} bytes, dynamic_dispatch={})",
            cache_dir.display(),
            content_hash,
            spirv_modules.iter().map(Vec::len).sum::<usize>(),
            has_dynamic_dispatch
        );
        return Ok(WorldgenLinkOutput {
            spirv_modules,
            biome_generator_ids,
            cache_hit: true,
            content_hash,
            has_dynamic_dispatch,
        });
    }

    let work_dir = env::temp_dir().join(format!(
        "vox_slang_link_{}_{}_{:016x}",
        std::process::id(),
        LINK_SEQUENCE.fetch_add(1, Ordering::Relaxed),
        content_hash
    ));
    let conformances: &[String] = if has_dynamic_dispatch {
        &unique_generators
    } else {
        &[]
    };
    let config_source = build_link_config(
        assets,
        pipeline_struct,
        &single_generator,
        has_dynamic_dispatch,
    );
    let compiled = compile_entry_points(
        &slangc_path,
        &base_shader_dir,
        &work_dir,
        assets,
        &config_source,
        shader_debug,
        conformances,
        &missing_entry_points,
    );
    let _ = fs::remove_dir_all(&work_dir);

    for (entry_point, spirv_bytes) in compiled? {
        validate_worldgen_spirv(&spirv_bytes, entry_point).map_err(|error| {
            SlangLinkError::ReflectionFailed(format!("{}: {}", entry_point.name(), error))
        })?;
        spirv_modules[entry_point as usize] = spirv_bytes;
    }

    if fs::create_dir_all(&cache_dir).is_ok() {
        for &entry_point in &missing_entry_points {
            write_cache_file(
                &cache_paths[entry_point as usize],
                &spirv_modules[entry_point as usize],
            );
        }
    }

    info!(
        "Slang worldgen linkado: {} modulos, {} geradores (dynamic_dispatch={}), {} de {} pontos de entrada compilados, {} bytes -> '{}'",
        assets.worldgen_modules.len(),
        unique_generators.len(),
        has_dynamic_dispatch,
        missing_entry_points.len(),
        WORLDGEN_ENTRY_POINT_COUNT,
        spirv_modules.iter().map(Vec::len).sum::<usize>(),
        cache_dir.display()
    );

    Ok(WorldgenLinkOutput {
        spirv_modules,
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

fn build_link_config(
    assets: &VoxelAssets,
    pipeline_struct: &str,
    single_generator: &str,
    has_dynamic_dispatch: bool,
) -> String {
    let mut config_source = String::from("import worldgen_api;\n");
    for module in &assets.worldgen_modules {
        config_source.push_str(&format!("import {};\n", module.module_name));
    }
    config_source.push_str(&format!(
        "\nexport struct ActiveWorldPipeline : IWorldPipeline = {};\n",
        pipeline_struct
    ));
    config_source.push_str(&format!(
        "export static const bool HAS_DYNAMIC_BIOME_DISPATCH = {};\n",
        has_dynamic_dispatch
    ));
    config_source.push_str(&format!(
        "export struct SingleBiomeGenerator : IBiomeGenerator = {};\n",
        single_generator
    ));
    config_source
}

#[allow(clippy::too_many_arguments)]
fn compile_entry_points(
    slangc_path: &Path,
    base_shader_dir: &Path,
    work_dir: &Path,
    assets: &VoxelAssets,
    config_source: &str,
    shader_debug: bool,
    conformances: &[String],
    entry_points: &[WorldgenEntryPoint],
) -> Result<Vec<(WorldgenEntryPoint, Vec<u8>)>, SlangLinkError> {
    let _ = fs::remove_dir_all(work_dir);
    fs::create_dir_all(work_dir)?;
    for module in &assets.worldgen_modules {
        let module_file = work_dir.join(format!("{}.slang", module.module_name));
        fs::write(&module_file, module.slang_source.as_bytes())?;
    }
    let config_file = work_dir.join("worldgen_link_config.slang");
    fs::write(&config_file, config_source.as_bytes())?;

    let results: Vec<Result<(WorldgenEntryPoint, Vec<u8>), String>> = thread::scope(|scope| {
        let handles: Vec<_> = entry_points
            .iter()
            .map(|&entry_point| {
                let config_file = &config_file;
                scope.spawn(move || {
                    compile_entry_point(
                        slangc_path,
                        base_shader_dir,
                        work_dir,
                        config_file,
                        shader_debug,
                        conformances,
                        entry_point,
                    )
                    .map(|spirv_bytes| (entry_point, spirv_bytes))
                    .map_err(|message| {
                        format!("ponto de entrada '{}':\n{}", entry_point.name(), message)
                    })
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
            })
            .collect()
    });

    let mut compiled = Vec::with_capacity(results.len());
    let mut failures = Vec::new();
    for result in results {
        match result {
            Ok(module) => compiled.push(module),
            Err(message) => failures.push(message),
        }
    }
    if !failures.is_empty() {
        return Err(SlangLinkError::CompileFailed(failures.join("\n")));
    }
    Ok(compiled)
}

fn compile_entry_point(
    slangc_path: &Path,
    base_shader_dir: &Path,
    work_dir: &Path,
    config_file: &Path,
    shader_debug: bool,
    conformances: &[String],
    entry_point: WorldgenEntryPoint,
) -> Result<Vec<u8>, String> {
    let output_spv = work_dir.join(format!("{}.spv", entry_point.name()));
    let mut command = Command::new(slangc_path);
    command
        .arg(base_shader_dir.join(entry_point.source_file()))
        .arg(config_file)
        .arg("-I")
        .arg(base_shader_dir)
        .arg("-I")
        .arg(work_dir)
        .arg("-target")
        .arg("spirv")
        .arg("-profile")
        .arg("spirv_1_6")
        .args(optimization_flags(shader_debug))
        .arg("-emit-spirv-directly")
        .arg("-fvk-use-entrypoint-name")
        .arg("-entry")
        .arg(entry_point.name());
    for (conformance_id, struct_name) in conformances.iter().enumerate() {
        command.arg("-conformance").arg(format!(
            "{}:IBiomeGenerator={}",
            struct_name, conformance_id
        ));
    }
    command.arg("-o").arg(&output_spv);

    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    fs::read(&output_spv).map_err(|error| error.to_string())
}

fn write_cache_file(cache_path: &Path, spirv_bytes: &[u8]) {
    let temporary_path = cache_path.with_extension(format!(
        "tmp_{}_{}",
        std::process::id(),
        LINK_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    if fs::write(&temporary_path, spirv_bytes).is_err()
        || fs::rename(&temporary_path, cache_path).is_err()
    {
        let _ = fs::remove_file(&temporary_path);
    }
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
    let executable_name = format!("slangc{}", env::consts::EXE_SUFFIX);
    let local_bin = shader_dir.join(&executable_name);
    if local_bin.is_file() {
        return Ok(local_bin);
    }
    if let Ok(vulkan_sdk) = env::var("VULKAN_SDK") {
        for bin_dir in ["bin", "Bin"] {
            let sdk_bin = Path::new(&vulkan_sdk).join(bin_dir).join(&executable_name);
            if sdk_bin.is_file() {
                return Ok(sdk_bin);
            }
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

fn optimization_flags(shader_debug: bool) -> &'static [&'static str] {
    if shader_debug {
        &["-g2", "-O0"]
    } else {
        &["-O1"]
    }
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
    payload.extend_from_slice(b"shader_opt:");
    payload.extend_from_slice(optimization_flags(shader_debug).concat().as_bytes());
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

fn validate_worldgen_spirv(
    spirv_bytes: &[u8],
    entry_point: WorldgenEntryPoint,
) -> Result<(), SlangLinkError> {
    let summary = reflect_spirv(spirv_bytes)
        .map_err(|err| SlangLinkError::ReflectionFailed(err.to_string()))?;
    if summary.entry_point_names != [entry_point.name()] {
        return Err(SlangLinkError::ReflectionFailed(format!(
            "pontos de entrada {:?}, esperado '{}'",
            summary.entry_point_names,
            entry_point.name()
        )));
    }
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
            "vox_spirv_val_{}_{}_{:016x}.spv",
            std::process::id(),
            LINK_SEQUENCE.fetch_add(1, Ordering::Relaxed),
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
    fn module_with_unexpected_entry_point_name_is_rejected() {
        let test_dir = isolated_shader_dir("entry_name");
        let linked = link_worldgen_shaders(&test_dir, &core_worldgen_assets()).expect("link");
        let columns = linked.spirv(WorldgenEntryPoint::Columns2d);
        assert!(validate_worldgen_spirv(columns, WorldgenEntryPoint::Columns2d).is_ok());
        assert!(validate_worldgen_spirv(columns, WorldgenEntryPoint::LodGenerate).is_err());
        let _ = fs::remove_dir_all(&test_dir);
    }

    fn assert_every_module_valid(linked: &WorldgenLinkOutput) {
        for entry_point in WorldgenEntryPoint::ALL {
            assert_spirv_val(linked.spirv(entry_point));
        }
    }

    fn isolated_shader_dir(label: &str) -> PathBuf {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let test_dir =
            env::temp_dir().join(format!("vox_wg_{}_test_{}", label, std::process::id()));
        let _ = fs::remove_dir_all(&test_dir);
        fs::create_dir_all(&test_dir).unwrap();
        let shaders_dst = test_dir.join("shaders");
        let shaders_src = repo_root.join("src/assets/shaders");
        fs::create_dir_all(shaders_dst.join("lib")).unwrap();
        for rel in ENGINE_WORLDGEN_BASE_FILES {
            fs::copy(shaders_src.join(rel), shaders_dst.join(rel)).unwrap();
        }
        test_dir
    }

    #[test]
    fn link_core_worldgen_single_generator_and_cache_hit() {
        let test_dir = isolated_shader_dir("cache");
        let assets = core_worldgen_assets();
        let first = link_worldgen_shaders(&test_dir, &assets).expect("link core worldgen");
        assert!(!first.cache_hit);
        assert!(!first.has_dynamic_dispatch);
        assert_eq!(first.biome_generator_ids, vec![0, 0]);
        assert_every_module_valid(&first);

        let second = link_worldgen_shaders(&test_dir, &assets).expect("cache hit");
        assert!(second.cache_hit);
        assert_eq!(first.content_hash, second.content_hash);
        assert_eq!(first.spirv_modules, second.spirv_modules);

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn link_recompiles_only_the_missing_entry_point() {
        let test_dir = isolated_shader_dir("partial_cache");
        let assets = core_worldgen_assets();
        let first = link_worldgen_shaders(&test_dir, &assets).expect("link core worldgen");

        let cache_dir = test_dir.join("cache").join("worldgen");
        let cache_path = |entry_point: WorldgenEntryPoint| {
            cache_dir.join(format!(
                "worldgen_{:016x}_{}.spv",
                first.content_hash,
                entry_point.name()
            ))
        };
        let modified_at = |entry_point: WorldgenEntryPoint| {
            fs::metadata(cache_path(entry_point))
                .and_then(|metadata| metadata.modified())
                .expect("arquivo de cache")
        };
        let untouched_before = modified_at(WorldgenEntryPoint::Columns2d);
        fs::remove_file(cache_path(WorldgenEntryPoint::LodGenerate)).unwrap();

        let second = link_worldgen_shaders(&test_dir, &assets).expect("relink parcial");
        assert!(!second.cache_hit);
        assert_eq!(first.spirv_modules, second.spirv_modules);
        assert_eq!(untouched_before, modified_at(WorldgenEntryPoint::Columns2d));
        assert!(cache_path(WorldgenEntryPoint::LodGenerate).is_file());
        assert_eq!(
            fs::read_dir(&cache_dir).unwrap().count(),
            WorldgenEntryPoint::ALL.len()
        );

        let _ = fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn link_failure_names_the_entry_point() {
        let test_dir = isolated_shader_dir("failure");
        let mut assets = core_worldgen_assets();
        assets.worldgen_config.pipeline_name = "test:MissingPipeline".to_owned();

        let error = link_worldgen_shaders(&test_dir, &assets).expect_err("pipeline inexistente");
        let message = error.to_string();
        assert!(matches!(error, SlangLinkError::CompileFailed(_)));
        assert!(message.contains("generate_voxels"), "{message}");
        assert!(message.contains("MissingPipeline"), "{message}");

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
        assert_every_module_valid(&linked);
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
        assert_every_module_valid(&linked);
    }
}
