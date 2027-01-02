mod audio;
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
    ore_rules: usize,
    sounds: usize,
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
        "vox-pack: gerado '{}' ({} bytes) — {} mods, {} blocos, {} malhas, {} texturas ({}x{}x{}, {} mips), {} emissores, {} biomas, {} estruturas ({} vínculos), {} espécies de vegetação, {} regras de minério, {} sons",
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
        summary.ore_rules,
        summary.sounds,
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
        ore_rules: pack_data.ore_rules.len(),
        sounds: pack_data.audio.events.len(),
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

    #[test]
    fn packs_and_roundtrips_caves_underground_biomes_and_ore_overrides() {
        use vox_vpack::caves::CompiledCaveConfig;
        use vox_vpack::ores::{CompiledOreRules, OreCatalog};
        use vox_vpack::underground::CompiledUndergroundBiomes;
        use vox_vpack::vmod::{VmodEntryKind, VmodInputEntry, vmod_encode};

        let temp_dir =
            std::env::temp_dir().join(format!("vox_pack_ugw_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("criar temp_dir");

        let manifest_a = r#"{
            "id": "base",
            "version": "1.0.0",
            "dependencies": [],
            "worldgen": {
                "caves": {
                    "enabled": true,
                    "world_floor": 4,
                    "maximum_depth": 140,
                    "minimum_roof": 6,
                    "layers": [
                        {
                            "name": "main_tunnels",
                            "kind": "tunnel",
                            "enabled": true,
                            "noise_type": "simplex",
                            "octaves": 2,
                            "frequency": 0.015,
                            "threshold": 0.14
                        }
                    ]
                },
                "underground_biomes": {
                    "climate": {
                        "temperature_frequency": 0.005,
                        "humidity_frequency": 0.006,
                        "weirdness_frequency": 0.007,
                        "vertical_scale": 1.4,
                        "noise_type": "perlin",
                        "octaves": 2
                    }
                }
            }
        }"#;
        let cube_mesh = r#"{"name":"stone","mesh":"builtin:cube","texture":"tex"}"#;
        let stone_block = r#"{"name":"stone","mesh":"builtin:cube","texture":"tex","tags":["stone"]}"#;
        let ore_block = r#"{"name":"iron_ore","mesh":"builtin:cube","texture":"tex"}"#;
        let slate_block = r#"{"name":"slate","mesh":"builtin:cube","texture":"tex"}"#;
        let surface_biome = r#"{
            "name": "plains",
            "climate": {"temperature": 0.0, "humidity": 0.0},
            "base_height": 64,
            "surface_block": "stone",
            "subsurface_block": "stone",
            "deep_block": "stone"
        }"#;
        let cave_biome = r#"{
            "name": "deep_slate",
            "underground": true,
            "climate": {"temperature": -0.2, "humidity": 0.3, "weirdness": 0.5},
            "climate_weight": 1.2,
            "depth": {"min": 20, "max": 120},
            "altitude": {"min": 4, "max": 90},
            "surface_biomes": ["plains"],
            "surface_block": "slate",
            "floor_block": "slate",
            "subsurface_block": "slate",
            "deep_block": "slate",
            "wall_block": "stone",
            "ceiling_block": "slate",
            "floor_depth": 2,
            "cave_modifier": {"width_scale": 1.3, "carving": true}
        }"#;
        let iron_ore = r##"{
            "name": "iron",
            "block": "iron_ore",
            "host_blocks": ["#stone"],
            "replace_map": [{"host": "slate", "block": "iron_ore"}],
            "biomes": ["plains", "deep_slate"],
            "biome_chances": [{"biome": "deep_slate", "chance": 1.5}],
            "altitude": {"min": 4, "max": 64},
            "depth": {"min": 4, "max": 120},
            "distribution": {"kind": "triangular", "peak": 24},
            "veins_per_chunk": 8.0,
            "chance": 0.9,
            "vein_size": {"min": 3, "max": 7},
            "vein_shape": "ellipsoid",
            "air_exposure": "avoid",
            "avoid_blocks": [{"block": "water", "radius": 2}],
            "near_blocks": [{"tag": "#stone", "radius": 1}],
            "priority": 10
        }"##;
        let mut png_bytes = Vec::new();
        image::RgbaImage::from_pixel(16, 16, image::Rgba([128, 128, 128, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .expect("gerar png");

        let _ = cube_mesh;
        let base_entries = [
            VmodInputEntry { kind: VmodEntryKind::Manifest, path: "mod.json", data: manifest_a.as_bytes() },
            VmodInputEntry { kind: VmodEntryKind::TexturePng, path: "textures/tex.png", data: &png_bytes },
            VmodInputEntry { kind: VmodEntryKind::BlockJson, path: "blocks/stone.json", data: stone_block.as_bytes() },
            VmodInputEntry { kind: VmodEntryKind::BlockJson, path: "blocks/iron_ore.json", data: ore_block.as_bytes() },
            VmodInputEntry { kind: VmodEntryKind::BlockJson, path: "blocks/slate.json", data: slate_block.as_bytes() },
            VmodInputEntry { kind: VmodEntryKind::BiomeJson, path: "biomes/plains.json", data: surface_biome.as_bytes() },
            VmodInputEntry { kind: VmodEntryKind::BiomeJson, path: "biomes/deep_slate.json", data: cave_biome.as_bytes() },
            VmodInputEntry { kind: VmodEntryKind::OreJson, path: "ores/iron.json", data: iron_ore.as_bytes() },
        ];
        let base_vmod_path = temp_dir.join("base.vmod");
        fs::write(&base_vmod_path, vmod_encode("base", "1.0.0", &base_entries).expect("encode base"))
            .expect("gravar base.vmod");

        let manifest_b = r#"{"id":"patch","version":"1.0.0","dependencies":["base"]}"#;
        let ore_override = r#"{"override":"base:iron","mode":"patch","priority":25,"veins_per_chunk":12.0}"#;
        let patch_entries = [
            VmodInputEntry { kind: VmodEntryKind::Manifest, path: "mod.json", data: manifest_b.as_bytes() },
            VmodInputEntry { kind: VmodEntryKind::OverrideJson, path: "overrides/ores/iron.json", data: ore_override.as_bytes() },
        ];
        let patch_vmod_path = temp_dir.join("patch.vmod");
        fs::write(&patch_vmod_path, vmod_encode("patch", "1.0.0", &patch_entries).expect("encode patch"))
            .expect("gravar patch.vmod");

        let out_vpack = temp_dir.join("out.vpack");
        let options = PackOptions {
            vmod_paths: vec![
                base_vmod_path.to_string_lossy().into_owned(),
                patch_vmod_path.to_string_lossy().into_owned(),
            ],
            output_path: out_vpack.clone(),
            previous_idmap: None,
            idmap_output_path: None,
            max_mip_levels: 0,
        };
        let summary = pack_vmods(&options).expect("pack_vmods com cavernas/minérios");
        assert_eq!(summary.ore_rules, 1);

        let decoded =
            decode_vpack(&fs::read(&out_vpack).expect("ler out.vpack")).expect("decode v17");
        let _ = fs::remove_dir_all(&temp_dir);

        let graphs = decoded.compile_noise_graphs().expect("graphs");
        let caves = CompiledCaveConfig::from_json_or_default(&decoded.cave_config_json, &graphs)
            .expect("caves");
        assert_eq!(caves.layers.len(), 1);
        assert_eq!(caves.config.maximum_depth, 140);

        let underground = CompiledUndergroundBiomes::from_json_or_fallback(
            &decoded.underground_biomes_json,
            &decoded.biome_definitions,
            decoded.biome_globals.num_biomas as usize,
            &graphs,
        )
        .expect("underground");
        assert_eq!(underground.biomes.len(), 1);
        assert_eq!(underground.biomes[0].floor_depth, 2);
        assert!((underground.biomes[0].cave_width_scale - 1.3).abs() < 1e-5);
        assert_eq!(underground.surface_filters, vec![0]);

        let ores = CompiledOreRules::compile(
            &decoded.ore_rules,
            &OreCatalog {
                block_names: &decoded.block_names,
                block_tags: &decoded.block_tags,
                biome_names: &decoded.biome_names,
            },
        )
        .expect("ores");
        assert_eq!(ores.rules.len(), 1);
        assert_eq!(ores.rules[0].priority, 25);
        assert!((ores.rules[0].veins_per_chunk - 12.0).abs() < 1e-5);
    }

    #[test]
    fn texture_sheets_become_consecutive_layers_of_the_pack() {
        use vox_vpack::texture_animation::{TextureAnimation, TextureAnimationMode};

        let first_frame = image::Rgba([250, 10, 10, 255]);
        let second_frame = image::Rgba([10, 250, 10, 255]);
        let third_frame = image::Rgba([10, 10, 250, 255]);
        let frames = [first_frame, second_frame, third_frame];
        let sheet = image::RgbaImage::from_fn(16, 48, |_, row| frames[(row / 16) as usize]);
        let still = image::RgbaImage::from_pixel(16, 16, image::Rgba([128, 128, 128, 255]));
        let blocks = [
            r#"{"name":"stone","mesh":"builtin:cube","texture":"still"}"#,
            r#"{"name":"lamp","mesh":"builtin:cube","texture":{"sheet":"sheet","frame_ms":200}}"#,
            r#"{"name":"portal","mesh":"builtin:cube","texture":{"all":"still","front":{"sheet":"sheet","mode":"ping_pong","blend":true}}}"#,
        ];
        let data = pack_textured_blocks("valid", &sheet, &still, &blocks).expect("empacotar");

        let faces_of = |name: &str| {
            let index = data
                .block_names
                .iter()
                .position(|block_name| block_name == name)
                .expect("bloco no pacote");
            data.block_registry[index].albedo_faces
        };
        let still_layer = faces_of("fire:stone")[0];
        let lamp = TextureAnimation {
            frame_ms: 200,
            ..TextureAnimation::default()
        };
        let portal = TextureAnimation {
            mode: TextureAnimationMode::PingPong,
            blend: true,
            ..TextureAnimation::default()
        };
        let base_layer = vox_vpack::texture_animation::texture_face_layer(faces_of("fire:lamp")[0]);
        assert_eq!(data.texture_mip_chain.layers, 4);
        assert_eq!(faces_of("fire:stone"), [still_layer; 6]);
        assert_eq!(faces_of("fire:lamp"), [lamp.pack_face(base_layer, 3); 6]);
        let portal_faces = faces_of("fire:portal");
        assert_eq!(portal_faces[4], portal.pack_face(base_layer, 3));
        assert_eq!(portal_faces[5], still_layer);

        let layer_bytes = 16 * 16 * 4;
        for (frame, color) in frames.iter().enumerate() {
            let start = (base_layer as usize + frame) * layer_bytes;
            let pixels = &data.texture_mip_chain.pixels[start..start + layer_bytes];
            assert!(pixels.chunks_exact(4).all(|pixel| pixel == color.0));
        }
    }

    #[test]
    fn texture_sheet_with_an_uneven_grid_is_refused() {
        let sheet = image::RgbaImage::from_pixel(16, 48, image::Rgba([1, 2, 3, 255]));
        let still = image::RgbaImage::from_pixel(16, 16, image::Rgba([1, 2, 3, 255]));
        let blocks = [
            r#"{"name":"stone","mesh":"builtin:cube","texture":"still"}"#,
            r#"{"name":"lamp","mesh":"builtin:cube","texture":{"sheet":"sheet","rows":5}}"#,
        ];
        let Err(message) = pack_textured_blocks("uneven", &sheet, &still, &blocks) else {
            panic!("a grade inválida deveria ser recusada");
        };
        assert!(message.contains("não se divide"), "{message}");
    }

    fn pack_textured_blocks(
        label: &str,
        sheet: &image::RgbaImage,
        still: &image::RgbaImage,
        blocks: &[&str],
    ) -> Result<vox_vpack::VpackData, String> {
        use vox_vpack::vmod::{VmodEntryKind, VmodInputEntry, vmod_encode};

        let temp_dir = std::env::temp_dir().join(format!(
            "vox_pack_texture_sheet_{label}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("criar temp_dir");
        let [sheet_png, still_png] = [sheet, still].map(|image| {
            let mut png_bytes = Vec::new();
            image
                .write_to(
                    &mut std::io::Cursor::new(&mut png_bytes),
                    image::ImageFormat::Png,
                )
                .expect("gerar png");
            png_bytes
        });
        let manifest = br#"{"id":"fire","version":"1.0.0","dependencies":[]}"#;
        let biome = br#"{
            "name": "plains",
            "climate": {"temperature": 0.0, "humidity": 0.0},
            "base_height": 64,
            "surface_block": "stone",
            "subsurface_block": "stone",
            "deep_block": "stone"
        }"#;
        let block_paths: Vec<String> = (0..blocks.len())
            .map(|index| format!("blocks/block_{index}.json"))
            .collect();
        let entry = |kind, path, data| VmodInputEntry { kind, path, data };
        let mut entries = vec![
            entry(VmodEntryKind::Manifest, "mod.json", manifest.as_slice()),
            entry(VmodEntryKind::TexturePng, "textures/sheet.png", &sheet_png),
            entry(VmodEntryKind::TexturePng, "textures/still.png", &still_png),
            entry(
                VmodEntryKind::BiomeJson,
                "biomes/plains.json",
                biome.as_slice(),
            ),
        ];
        for (path, block) in block_paths.iter().zip(blocks) {
            entries.push(entry(VmodEntryKind::BlockJson, path, block.as_bytes()));
        }
        let vmod_path = temp_dir.join("fire.vmod");
        fs::write(
            &vmod_path,
            vmod_encode("fire", "1.0.0", &entries).expect("codificar vmod"),
        )
        .expect("gravar vmod");
        let output_path = temp_dir.join("out.vpack");
        let result = pack_vmods(&PackOptions {
            vmod_paths: vec![vmod_path.to_string_lossy().into_owned()],
            output_path: output_path.clone(),
            previous_idmap: None,
            idmap_output_path: None,
            max_mip_levels: 0,
        })
        .map(|_| {
            decode_vpack(&fs::read(&output_path).expect("ler pacote")).expect("decodificar pacote")
        });
        let _ = fs::remove_dir_all(&temp_dir);
        result
    }
}
