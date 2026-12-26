use std::path::Path;

use thiserror::Error;
use wasmtime::ExternType;

use crate::config::Config;
use crate::slang_linker::{SlangLinkError, link_worldgen_shaders};
use crate::voxel_assets::{AssetsError, VoxelAssets};
use crate::wasm_aot_cache::{DEFAULT_WASM_AOT_CACHE_DIR, load_or_compile_module};
use crate::wasm_ecs_runtime::{WasmEcsError, create_ecs_engine};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentCheckReport {
    pub block_count: usize,
    pub ecs_module_count: usize,
    pub worldgen_cache_hit: bool,
    pub provisioned_device_bytes: u64,
}

#[derive(Debug, Error)]
pub enum ContentCheckError {
    #[error(transparent)]
    Assets(#[from] AssetsError),
    #[error(transparent)]
    Worldgen(#[from] SlangLinkError),
    #[error(transparent)]
    Wasm(#[from] WasmEcsError),
}

pub fn check_content(
    config: &Config,
    shader_dir: &Path,
    pack_path: &Path,
) -> Result<ContentCheckReport, ContentCheckError> {
    let _zone = vox_tracy::zone_span("check_content");
    let assets = VoxelAssets::load(pack_path)?;
    let worldgen = link_worldgen_shaders(shader_dir, &assets)?;
    compile_ecs_modules(&assets, Path::new(DEFAULT_WASM_AOT_CACHE_DIR))?;
    Ok(ContentCheckReport {
        block_count: assets.block_names.len(),
        ecs_module_count: assets.ecs_wasm_modules.len(),
        worldgen_cache_hit: worldgen.cache_hit,
        provisioned_device_bytes: config.provisioned_device_bytes,
    })
}

fn compile_ecs_modules(assets: &VoxelAssets, cache_dir: &Path) -> Result<(), WasmEcsError> {
    let _zone = vox_tracy::zone_span("check_content_wasm");
    let engine = create_ecs_engine()?;
    for module in &assets.ecs_wasm_modules {
        let label = format!("{}:{}", module.mod_id, module.module_name);
        let (compiled, _) = load_or_compile_module(&engine, cache_dir, &label, &module.wasm_bytes)
            .map_err(|message| WasmEcsError::Compile {
                module: label.clone(),
                message,
            })?;
        if !compiled
            .get_export("memory")
            .is_some_and(|export| matches!(export, ExternType::Memory(_)))
        {
            return Err(WasmEcsError::MissingMemory { module: label });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_content_reports_a_missing_pack() {
        let config = Config::parse_from_str("", "padrao").expect("padroes validos");
        let result = check_content(&config, Path::new("."), Path::new("inexistente.vpack"));
        assert!(matches!(result, Err(ContentCheckError::Assets(_))));
    }
}
