mod builder;
mod builder_assets;
mod builder_world;
mod prefabs;
mod resolver;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use serde::Deserialize;
use vox_vpack::{TEXTURE_MIP_LEVELS_CAP, encode_vpack};

use crate::builder::build_vpack_data;
use crate::resolver::{FLUID_IDMAP_PREFIX, ResolvedPack, WATER_FLUID_ID, load_all_vmods, resolve_mods};

#[derive(Deserialize)]
struct ModsListFile {
    mods: Vec<String>,
}

struct PackOptions {
    vmod_paths: Vec<String>,
    output_path: PathBuf,
    previous_idmap: Option<PathBuf>,
    idmap_output_path: Option<PathBuf>,
    max_mip_levels: u32,
}

struct PackSummary {
    encoded_bytes: usize,
    mods: usize,
    blocks: usize,
    meshes: usize,
    texture_width: u32,
    texture_height: u32,
    texture_layers: u32,
    mip_levels: u32,
    emitters: usize,
    biomes: usize,
    structures: usize,
    biome_structures: usize,
    vegetation_rules: usize,
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let options = match parse_arguments(&arguments) {
        Ok(options) => options,
        Err(message) => fatal(&message),
    };

    if options.vmod_paths.is_empty() || options.output_path.as_os_str().is_empty() {
        print_usage();
        process::exit(1);
    }

    let summary = match pack_vmods(&options) {
        Ok(summary) => summary,
        Err(message) => fatal(&message),
    };

    println!(
        "vox-pack: gerado '{}' ({} bytes) — {} mods, {} blocos, {} malhas, {} texturas ({}x{}x{}, {} mips), {} emissores, {} biomas, {} estruturas ({} vínculos), {} espécies de vegetação",
        options.output_path.display(),
        summary.encoded_bytes,
        summary.mods,
        summary.blocks,
        summary.meshes,
        summary.texture_layers,
        summary.texture_width,
        summary.texture_height,
        summary.texture_layers,
        summary.mip_levels,
        summary.emitters,
        summary.biomes,
        summary.structures,
        summary.biome_structures,
        summary.vegetation_rules,
    );
}

fn pack_vmods(options: &PackOptions) -> Result<PackSummary, String> {
    let loaded_mods = load_all_vmods(&options.vmod_paths)?;
    let mut resolved = resolve_mods(&loaded_mods, options.previous_idmap.as_deref())?;
    let pack_data = build_vpack_data(&mut resolved, options.max_mip_levels)?;
    let encoded_bytes =
        encode_vpack(&pack_data).map_err(|error| format!("falha ao codificar .vpack: {error}"))?;

    if let Some(parent_directory) = options.output_path.parent()
        && !parent_directory.as_os_str().is_empty()
    {
        fs::create_dir_all(parent_directory).map_err(|error| {
            format!(
                "falha ao criar diretório '{}': {error}",
                parent_directory.display()
            )
        })?;
    }
    fs::write(&options.output_path, &encoded_bytes).map_err(|error| {
        format!(
            "falha ao gravar '{}': {error}",
            options.output_path.display()
        )
    })?;

    if let Some(ref idmap_path) = options.idmap_output_path {
        write_idmap_file(idmap_path, &pack_data.block_names, &resolved)?;
    }

    Ok(PackSummary {
        encoded_bytes: encoded_bytes.len(),
        mods: pack_data.mods.len(),
        blocks: pack_data.block_registry.len().saturating_sub(1),
        meshes: pack_data.mesh_templates.len().saturating_sub(1),
        texture_width: pack_data.texture_mip_chain.width,
        texture_height: pack_data.texture_mip_chain.height,
        texture_layers: pack_data.texture_mip_chain.layers,
        mip_levels: pack_data.texture_mip_chain.level_count,
        emitters: pack_data.emitter_definitions.len().saturating_sub(1),
        biomes: pack_data.biome_definitions.len(),
        structures: pack_data.structure_definitions.len(),
        biome_structures: pack_data.biome_structures.len(),
        vegetation_rules: pack_data.vegetation_rules.len(),
    })
}

fn print_usage() {
    println!("Uso:");
    println!("  vox-pack <mod1.vmod> [mod2.vmod ...] -o <saida.vpack> [opções]");
    println!("  vox-pack --mods <mods.json> -o <saida.vpack> [opções]");
    println!("Opções:");
    println!("  --previous-idmap <arquivo.json>  Preserva IDs de blocos existentes");
    println!("  --idmap-out <arquivo.json>       Grava mapa canônico nome -> id");
    println!("  --max-mip-levels <N>             Limita níveis de mipmap (0 = cadeia completa)");
}

fn fatal(message: &str) -> ! {
    eprintln!("vox-pack ERRO: {message}");
    process::exit(1);
}

fn parse_arguments(arguments: &[String]) -> Result<PackOptions, String> {
    let mut vmod_paths = Vec::new();
    let mut output_path = PathBuf::new();
    let mut previous_idmap = None;
    let mut idmap_output_path = None;
    let mut max_mip_levels = 0u32;

    let mut index = 0;
    while index < arguments.len() {
        let argument = &arguments[index];
        match argument.as_str() {
            "-o" | "--output" => {
                if index + 1 >= arguments.len() {
                    return Err(format!("opção '{argument}' exige caminho"));
                }
                output_path = PathBuf::from(&arguments[index + 1]);
                index += 2;
            }
            "--mods" => {
                if index + 1 >= arguments.len() {
                    return Err("opção '--mods' exige arquivo JSON".to_string());
                }
                load_mods_list_json(Path::new(&arguments[index + 1]), &mut vmod_paths)?;
                index += 2;
            }
            "--previous-idmap" => {
                if index + 1 >= arguments.len() {
                    return Err("opção '--previous-idmap' exige caminho".to_string());
                }
                previous_idmap = Some(PathBuf::from(&arguments[index + 1]));
                index += 2;
            }
            "--idmap-out" => {
                if index + 1 >= arguments.len() {
                    return Err("opção '--idmap-out' exige caminho".to_string());
                }
                idmap_output_path = Some(PathBuf::from(&arguments[index + 1]));
                index += 2;
            }
            "--max-mip-levels" => {
                if index + 1 >= arguments.len() {
                    return Err("opção '--max-mip-levels' exige inteiro".to_string());
                }
                let parsed_value = arguments[index + 1]
                    .parse::<u32>()
                    .ok()
                    .filter(|value| *value <= TEXTURE_MIP_LEVELS_CAP as u32)
                    .ok_or_else(|| {
                        format!(
                            "--max-mip-levels inválido '{}' (esperado 0..{TEXTURE_MIP_LEVELS_CAP})",
                            arguments[index + 1]
                        )
                    })?;
                max_mip_levels = parsed_value;
                index += 2;
            }
            _ => {
                if argument.starts_with('-') {
                    return Err(format!("opção desconhecida '{argument}'"));
                }
                vmod_paths.push(argument.clone());
                index += 1;
            }
        }
    }

    Ok(PackOptions {
        vmod_paths,
        output_path,
        previous_idmap,
        idmap_output_path,
        max_mip_levels,
    })
}

fn load_mods_list_json(list_path: &Path, destination: &mut Vec<String>) -> Result<(), String> {
    let file_bytes = fs::read(list_path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", list_path.display()))?;
    let document: ModsListFile = serde_json::from_slice(&file_bytes)
        .map_err(|error| format!("{}: JSON inválido: {error}", list_path.display()))?;
    destination.extend(document.mods);
    Ok(())
}

fn write_idmap_file(
    output_path: &Path,
    block_names: &[String],
    resolved: &ResolvedPack,
) -> Result<(), String> {
    let mut content = String::from("{");
    let mut separator = "\n";
    write_id_entries(
        &mut content,
        &mut separator,
        "",
        block_names,
        &resolved.absent_block_ids,
        0,
    );
    write_id_entries(
        &mut content,
        &mut separator,
        FLUID_IDMAP_PREFIX,
        &resolved.fluid_id_order,
        &resolved.absent_fluid_ids,
        WATER_FLUID_ID,
    );
    content.push_str("\n}\n");

    if let Some(parent_directory) = output_path.parent()
        && !parent_directory.as_os_str().is_empty()
    {
        fs::create_dir_all(parent_directory).map_err(|error| {
            format!(
                "falha ao criar diretório '{}': {error}",
                parent_directory.display()
            )
        })?;
    }
    fs::write(output_path, content.as_bytes()).map_err(|error| {
        format!(
            "falha ao gravar idmap '{}': {error}",
            output_path.display()
        )
    })
}

fn write_id_entries(
    output: &mut String,
    separator: &mut &str,
    key_prefix: &str,
    names: &[String],
    absent_ids: &BTreeMap<u32, String>,
    first_id: u32,
) {
    let mut id_count = names.len() as u32;
    if let Some(&max_absent) = absent_ids.keys().next_back() {
        id_count = id_count.max(max_absent + 1);
    }
    for entry_id in first_id..id_count {
        let mut name = names
            .get(entry_id as usize)
            .map(String::as_str)
            .unwrap_or("");
        if name.is_empty()
            && let Some(absent_name) = absent_ids.get(&entry_id)
        {
            name = absent_name.as_str();
        }
        if name.is_empty() {
            continue;
        }
        output.push_str(&format!("{separator}  \"{key_prefix}{name}\": {entry_id}"));
        *separator = ",\n";
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use vox_vpack::decode_vpack;

    #[test]
    fn vox_pack_cli_matches_odin_game_vpack_and_idmap() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let core_vmod = workspace_root.join("bin/mods/core.vmod");
        let odin_vpack = workspace_root.join("bin/game.vpack");
        let odin_idmap = workspace_root.join("bin/game.idmap.json");
        if !core_vmod.is_file() || !odin_vpack.is_file() || !odin_idmap.is_file() {
            return;
        }

        let temp_dir =
            std::env::temp_dir().join(format!("vox_pack_cli_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("criar temp_dir");
        let rust_vpack = temp_dir.join("game.vpack");
        let rust_idmap = temp_dir.join("game.idmap.json");

        let options = PackOptions {
            vmod_paths: vec![core_vmod.to_string_lossy().into_owned()],
            output_path: rust_vpack.clone(),
            previous_idmap: None,
            idmap_output_path: Some(rust_idmap.clone()),
            max_mip_levels: 0,
        };
        pack_vmods(&options).expect("pack_vmods");

        let rust_idmap_text = fs::read_to_string(&rust_idmap).expect("ler rust idmap");
        let odin_idmap_text = fs::read_to_string(&odin_idmap).expect("ler odin idmap");
        let rust_idmap_json: BTreeMap<String, u32> =
            serde_json::from_str(&rust_idmap_text).expect("parse rust idmap");
        let odin_idmap_json: BTreeMap<String, u32> =
            serde_json::from_str(&odin_idmap_text).expect("parse odin idmap");
        assert_eq!(rust_idmap_json, odin_idmap_json);

        let rust_data =
            decode_vpack(&fs::read(&rust_vpack).expect("ler rust vpack")).expect("decode rust");
        let odin_data =
            decode_vpack(&fs::read(&odin_vpack).expect("ler odin vpack")).expect("decode odin");
        let _ = fs::remove_dir_all(&temp_dir);

        assert_eq!(rust_data.mods, odin_data.mods);
        assert_eq!(rust_data.block_names, odin_data.block_names);
        assert_eq!(rust_data.block_physics, odin_data.block_physics);
        assert_eq!(rust_data.block_behaviors, odin_data.block_behaviors);
        assert_eq!(rust_data.fluid_names, odin_data.fluid_names);
        assert_eq!(rust_data.fluid_definitions, odin_data.fluid_definitions);
        assert_eq!(rust_data.biome_globals, odin_data.biome_globals);
        assert_eq!(rust_data.biome_definitions, odin_data.biome_definitions);
        assert_eq!(rust_data.biome_noise_layers, odin_data.biome_noise_layers);
        assert_eq!(rust_data.biome_names, odin_data.biome_names);
        assert_eq!(rust_data.biome_generators, odin_data.biome_generators);
        assert_eq!(rust_data.biome_structures, odin_data.biome_structures);
        assert_eq!(
            rust_data.structure_definitions,
            odin_data.structure_definitions
        );
        assert_eq!(rust_data.structure_names, odin_data.structure_names);
        assert_eq!(rust_data.structure_handlers, odin_data.structure_handlers);
        assert_eq!(rust_data.structure_voxels, odin_data.structure_voxels);
        assert_eq!(
            rust_data.structure_palette_entries,
            odin_data.structure_palette_entries
        );
        assert_eq!(rust_data.structure_params, odin_data.structure_params);
        assert_eq!(rust_data.wasm_modules, odin_data.wasm_modules);
        assert_eq!(rust_data.ecs_wasm_modules, odin_data.ecs_wasm_modules);
        assert_eq!(rust_data.worldgen_modules, odin_data.worldgen_modules);
        assert_eq!(rust_data.worldgen_graphs, odin_data.worldgen_graphs);
        assert_eq!(rust_data.worldgen_config, odin_data.worldgen_config);
        assert_eq!(
            rust_data.texture_mip_chain.width,
            odin_data.texture_mip_chain.width
        );
        assert_eq!(
            rust_data.texture_mip_chain.height,
            odin_data.texture_mip_chain.height
        );
        assert_eq!(
            rust_data.texture_mip_chain.layers,
            odin_data.texture_mip_chain.layers
        );
        assert_eq!(
            rust_data.texture_mip_chain.level_count,
            odin_data.texture_mip_chain.level_count
        );
        assert_eq!(
            rust_data.texture_mip_chain.total_bytes,
            odin_data.texture_mip_chain.total_bytes
        );
        rust_data
            .compile_noise_graphs()
            .expect("compile_noise_graphs");
    }
}
