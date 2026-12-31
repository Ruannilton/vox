use std::env;
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process;

use image::{ImageFormat, ImageReader};
use serde::Deserialize;
use serde_json::Value;
use vox_vpack::MAX_ASSET_TEXTURE_DIM;
use vox_vpack::audio::{audio_entry_kind, parse_trigger_boxes, validate_audio_entry};
use vox_vpack::mesh_builtins::vmesh_parse_bytes;
use vox_vpack::types::STRUCTURE_KEY_CAPACITY;
use vox_vpack::vmod::{VmodEntryKind, VmodInputEntry, has_wasm_magic, is_valid_mod_id, vmod_decode, vmod_encode};
use vox_vpack::wfc::WfcRules;

const MAX_STRUCTURE_EXTENT_XZ: i32 = 256;
const MAX_STRUCTURE_EXTENT_Y: i32 = 512;

#[derive(Deserialize)]
struct ModManifest {
    id: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    dependencies: Vec<String>,
}

struct CollectedEntry {
    kind: VmodEntryKind,
    path: String,
    data: Vec<u8>,
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    if arguments.is_empty() {
        print_usage();
        process::exit(1);
    }

    if arguments[0] == "--inspect" {
        if arguments.len() < 2 {
            eprintln!("Erro: --inspect exige o caminho de um arquivo .vmod");
            process::exit(1);
        }
        if let Err(message) = inspect_vmod(Path::new(&arguments[1])) {
            fatal(&message);
        }
        return;
    }

    let mut source_directory = String::new();
    let mut output_path = String::new();
    let mut argument_index = 0;
    while argument_index < arguments.len() {
        let argument = &arguments[argument_index];
        if argument == "-o" || argument == "--output" {
            if argument_index + 1 >= arguments.len() {
                fatal(&format!("opção '{argument}' exige um caminho de saída"));
            }
            output_path = arguments[argument_index + 1].clone();
            argument_index += 2;
        } else if argument.starts_with('-') {
            fatal(&format!("opção desconhecida '{argument}'"));
        } else if source_directory.is_empty() {
            source_directory = argument.clone();
            argument_index += 1;
        } else {
            fatal(&format!("argumento posicional inesperado '{argument}'"));
        }
    }

    if source_directory.is_empty() || output_path.is_empty() {
        print_usage();
        process::exit(1);
    }

    if let Err(message) = compile_mod_directory(Path::new(&source_directory), Path::new(&output_path))
    {
        fatal(&message);
    }
}

fn print_usage() {
    println!("Uso:");
    println!("  vox-mod <diretorio_mod> -o <saida.vmod>");
    println!("  vox-mod --inspect <arquivo.vmod>");
}

fn fatal(message: &str) -> ! {
    eprintln!("vox-mod ERRO: {message}");
    process::exit(1);
}

fn inspect_vmod(file_path: &Path) -> Result<(), String> {
    let raw_bytes = fs::read(file_path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", file_path.display()))?;
    let archive = vmod_decode(&raw_bytes)
        .map_err(|error| format!("{}: {error}", file_path.display()))?;
    println!(
        "VMOD '{}' v{} ({} entradas, {} bytes)",
        archive.mod_id,
        archive.mod_version,
        archive.entries.len(),
        raw_bytes.len()
    );
    for entry in &archive.entries {
        println!(
            "  [{:?}] {:40} {:8} B  hash=0x{:016X}",
            entry.kind,
            entry.path,
            entry.data.len(),
            entry.content_hash
        );
    }
    Ok(())
}

fn compile_mod_directory(source_directory: &Path, output_path: &Path) -> Result<(), String> {
    let manifest_path = source_directory.join("mod.json");
    let manifest_bytes = fs::read(&manifest_path)
        .map_err(|_| format!("mod.json não encontrado em '{}'", source_directory.display()))?;
    let manifest: ModManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|error| format!("{}: JSON inválido: {error}", manifest_path.display()))?;

    if !is_valid_mod_id(&manifest.id) {
        return Err(format!(
            "{}: 'id' inválido '{}' (use apenas [a-z0-9_], 1..64 caracteres, diferente de 'builtin')",
            manifest_path.display(),
            manifest.id
        ));
    }
    if manifest.version.is_empty() {
        return Err(format!(
            "{}: campo 'version' obrigatório",
            manifest_path.display()
        ));
    }
    for dependency in &manifest.dependencies {
        if !is_valid_mod_id(dependency) {
            return Err(format!(
                "{}: dependência inválida '{dependency}'",
                manifest_path.display()
            ));
        }
        if dependency == &manifest.id {
            return Err(format!(
                "{}: mod não pode depender de si mesmo ('{dependency}')",
                manifest_path.display()
            ));
        }
    }

    let mut collected = vec![CollectedEntry {
        kind: VmodEntryKind::Manifest,
        path: "mod.json".to_string(),
        data: manifest_bytes,
    }];

    let categories: &[(&str, &str, VmodEntryKind)] = &[
        ("blocks", ".json", VmodEntryKind::BlockJson),
        ("overrides", ".json", VmodEntryKind::OverrideJson),
        ("biomes", ".json", VmodEntryKind::BiomeJson),
        ("emitters", ".json", VmodEntryKind::EmitterJson),
        ("fluids", ".json", VmodEntryKind::FluidJson),
        ("structures", ".json", VmodEntryKind::StructureJson),
        ("vegetation", ".json", VmodEntryKind::VegetationJson),
        ("ores", ".json", VmodEntryKind::OreJson),
        ("particles", ".json", VmodEntryKind::ParticleJson),
        ("meshes", ".json", VmodEntryKind::MeshJson),
        ("meshes", ".vmesh", VmodEntryKind::MeshVmesh),
        ("textures", ".png", VmodEntryKind::TexturePng),
        ("scripts", ".wasm", VmodEntryKind::WasmModule),
        ("wasm", ".wasm", VmodEntryKind::WasmModule),
        ("scripts", ".rs", VmodEntryKind::ScriptSource),
        ("scripts", ".c", VmodEntryKind::ScriptSource),
        ("scripts", ".h", VmodEntryKind::ScriptSource),
        ("worldgen", ".slang", VmodEntryKind::WorldgenSlang),
        ("worldgen/graphs", ".vgraph.json", VmodEntryKind::WorldgenGraph),
        ("ecs", ".wasm", VmodEntryKind::EcsWasmModule),
        ("ecs", ".rs", VmodEntryKind::EcsScriptSource),
        ("ecs", ".c", VmodEntryKind::EcsScriptSource),
        ("ecs", ".h", VmodEntryKind::EcsScriptSource),
        ("ecs/components", ".component.json", VmodEntryKind::EcsComponentJson),
        ("ecs/systems", ".system.json", VmodEntryKind::EcsSystemJson),
        ("mobs", ".json", VmodEntryKind::MobJson),
        ("mobs/rigs", ".rig.json", VmodEntryKind::MobRigJson),
        ("mobs/models", ".bbmodel", VmodEntryKind::BlockbenchModel),
        ("models", ".bbmodel", VmodEntryKind::BlockbenchModel),
        ("ui/screens", ".json", VmodEntryKind::UiScreenJson),
        ("ui/styles", ".json", VmodEntryKind::UiStyleJson),
        ("ui/patches", ".json", VmodEntryKind::UiPatchJson),
        ("ui/textures", ".png", VmodEntryKind::UiTexturePng),
        ("ui/fonts", ".ttf", VmodEntryKind::UiFont),
        ("ui/fonts", ".otf", VmodEntryKind::UiFont),
    ];

    for &(subdirectory, extension, kind) in categories {
        collect_category(source_directory, subdirectory, extension, kind, &mut collected)?;
    }
    collect_sounds(source_directory, &mut collected)?;

    let input_entries: Vec<VmodInputEntry<'_>> = collected
        .iter()
        .map(|entry| VmodInputEntry {
            kind: entry.kind,
            path: &entry.path,
            data: &entry.data,
        })
        .collect();
    let encoded_bytes = vmod_encode(&manifest.id, &manifest.version, &input_entries)
        .map_err(|error| format!("falha ao codificar .vmod: {error}"))?;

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
    fs::write(output_path, &encoded_bytes)
        .map_err(|error| format!("falha ao gravar '{}': {error}", output_path.display()))?;

    println!(
        "vox-mod: '{}' v{} compilado -> {} ({} entradas, {} bytes)",
        manifest.id,
        manifest.version,
        output_path.display(),
        collected.len(),
        encoded_bytes.len()
    );
    Ok(())
}

fn collect_category(
    root_directory: &Path,
    subdirectory: &str,
    extension: &str,
    kind: VmodEntryKind,
    collected: &mut Vec<CollectedEntry>,
) -> Result<(), String> {
    let category_directory = root_directory.join(subdirectory);
    if !category_directory.exists() {
        return Ok(());
    }

    let mut relative_paths = Vec::new();
    walk_files_recursive(&category_directory, subdirectory, extension, &mut relative_paths)?;
    relative_paths.sort();

    for relative_path in relative_paths {
        collect_file(root_directory, relative_path, kind, collected)?;
    }
    Ok(())
}

fn collect_sounds(
    root_directory: &Path,
    collected: &mut Vec<CollectedEntry>,
) -> Result<(), String> {
    let sounds_directory = root_directory.join("sounds");
    if !sounds_directory.exists() {
        return Ok(());
    }
    let mut relative_paths = Vec::new();
    for extension in [".json", ".ogg"] {
        walk_files_recursive(&sounds_directory, "sounds", extension, &mut relative_paths)?;
    }
    relative_paths.sort();
    for relative_path in relative_paths {
        if let Some(kind) = audio_entry_kind(&relative_path) {
            collect_file(root_directory, relative_path, kind, collected)?;
        }
    }
    Ok(())
}

fn collect_file(
    root_directory: &Path,
    relative_path: String,
    kind: VmodEntryKind,
    collected: &mut Vec<CollectedEntry>,
) -> Result<(), String> {
    let disk_path = root_directory.join(&relative_path);
    let file_bytes = fs::read(&disk_path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", disk_path.display()))?;
    validate_entry(&relative_path, kind, &file_bytes)?;
    collected.push(CollectedEntry {
        kind,
        path: relative_path,
        data: file_bytes,
    });
    Ok(())
}

fn walk_files_recursive(
    disk_directory: &Path,
    logical_prefix: &str,
    extension: &str,
    results: &mut Vec<String>,
) -> Result<(), String> {
    let entries = fs::read_dir(disk_directory).map_err(|error| {
        format!(
            "falha ao listar diretório '{}': {error}",
            disk_directory.display()
        )
    })?;
    for entry_result in entries {
        let entry = entry_result.map_err(|error| {
            format!(
                "falha ao ler entrada em '{}': {error}",
                disk_directory.display()
            )
        })?;
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let child_logical = format!("{logical_prefix}/{file_name}");
        let file_type = entry
            .file_type()
            .map_err(|error| format!("falha ao inspecionar '{}': {error}", entry.path().display()))?;
        if file_type.is_dir() {
            walk_files_recursive(&entry.path(), &child_logical, extension, results)?;
        } else if file_name.to_ascii_lowercase().ends_with(extension) {
            results.push(child_logical);
        }
    }
    Ok(())
}

fn validate_entry(logical_path: &str, kind: VmodEntryKind, data: &[u8]) -> Result<(), String> {
    match kind {
        VmodEntryKind::BlockJson
        | VmodEntryKind::OverrideJson
        | VmodEntryKind::BiomeJson
        | VmodEntryKind::EmitterJson
        | VmodEntryKind::FluidJson
        | VmodEntryKind::MeshJson
        | VmodEntryKind::WorldgenGraph
        | VmodEntryKind::ParticleJson
        | VmodEntryKind::UiScreenJson
        | VmodEntryKind::UiStyleJson
        | VmodEntryKind::UiPatchJson => {
            let parsed_value: Value = serde_json::from_slice(data)
                .map_err(|error| format!("{logical_path}: JSON inválido ({error})"))?;
            if kind == VmodEntryKind::OverrideJson {
                let object = parsed_value
                    .as_object()
                    .ok_or_else(|| format!("{logical_path}: override deve ser um objeto JSON"))?;
                let target_string = object
                    .get("override")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if !target_string.contains(':') {
                    return Err(format!(
                        "{logical_path}: override deve declarar '\"override\": \"namespace:nome\"'"
                    ));
                }
            }
        }
        VmodEntryKind::StructureJson => validate_structure_json(logical_path, data)?,
        VmodEntryKind::VegetationJson => validate_vegetation_json(logical_path, data)?,
        VmodEntryKind::OreJson => validate_ore_json(logical_path, data)?,
        VmodEntryKind::SoundJson
        | VmodEntryKind::AcousticMaterialJson
        | VmodEntryKind::SoundPatchJson
        | VmodEntryKind::AudioZoneJson
        | VmodEntryKind::SoundAssetOgg => {
            validate_audio_entry(kind, logical_path, data).map_err(|error| error.to_string())?;
        }
        VmodEntryKind::MeshVmesh => {
            vmesh_parse_bytes(logical_path, data)?;
        }
        VmodEntryKind::TexturePng => {
            let reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Png);
            let (width, height) = reader
                .into_dimensions()
                .map_err(|_| format!("{logical_path}: PNG inválido ou corrompido"))?;
            if width == 0
                || height == 0
                || width > MAX_ASSET_TEXTURE_DIM
                || height > MAX_ASSET_TEXTURE_DIM
            {
                return Err(format!(
                    "{logical_path}: dimensões inválidas {width}x{height} (máximo {MAX_ASSET_TEXTURE_DIM}x{MAX_ASSET_TEXTURE_DIM})"
                ));
            }
        }
        VmodEntryKind::WasmModule | VmodEntryKind::EcsWasmModule => {
            if !has_wasm_magic(data) {
                return Err(format!(
                    "{logical_path}: binário .wasm inválido (magic \\0asm ausente ou truncado)"
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_structure_json(logical_path: &str, data: &[u8]) -> Result<(), String> {
    let parsed_value: Value = serde_json::from_slice(data)
        .map_err(|error| format!("{logical_path}: JSON inválido ({error})"))?;
    let object = parsed_value
        .as_object()
        .ok_or_else(|| format!("{logical_path}: estrutura deve ser um objeto JSON"))?;

    let structure_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{logical_path}: estrutura deve declarar campo 'name' não vazio"))?;
    if structure_name.contains(':') {
        return Err(format!(
            "{logical_path}: 'name' de estrutura ('{structure_name}') não pode conter ':' (use overrides/)"
        ));
    }

    let kind_name = object.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind_name != "static" && kind_name != "procedural" && kind_name != "wfc" {
        return Err(format!(
            "{logical_path}: campo 'kind' deve ser 'static', 'procedural' ou 'wfc'"
        ));
    }

    parse_trigger_boxes(logical_path, &parsed_value.to_string())
        .map_err(|error| error.to_string())?;
    if let Some(anchor_value) = object.get("anchor_offset") {
        parse_structure_ivec3(logical_path, "anchor_offset", anchor_value)?;
    }
    if let Some(random_yaw_value) = object.get("random_yaw")
        && !random_yaw_value.is_boolean()
    {
        return Err(format!("{logical_path}: campo 'random_yaw' deve ser booleano"));
    }

    let mut has_on_tick = false;
    if let Some(events_value) = object.get("events") {
        let events_array = events_value
            .as_array()
            .ok_or_else(|| format!("{logical_path}: campo 'events' deve ser array"))?;
        for (event_index, event_entry) in events_array.iter().enumerate() {
            let event_name = event_entry
                .as_str()
                .ok_or_else(|| format!("{logical_path}: events[{event_index}] deve ser string"))?;
            match event_name {
                "on_spawn" | "on_broken" | "on_replaced" => {}
                "on_tick" => has_on_tick = true,
                _ => {
                    return Err(format!(
                        "{logical_path}: evento desconhecido '{event_name}' em 'events'"
                    ));
                }
            }
        }
    }

    let mut tick_interval_ms: i64 = 0;
    let mut has_tick_interval = false;
    if let Some(tick_value) = object.get("tick_interval_ms") {
        let parsed_tick = json_integer(tick_value).ok_or_else(|| {
            format!(
                "{logical_path}: 'tick_interval_ms' deve ser inteiro em [0, {}]",
                u32::MAX
            )
        })?;
        if parsed_tick < 0 || parsed_tick > i64::from(u32::MAX) {
            return Err(format!(
                "{logical_path}: 'tick_interval_ms' deve ser inteiro em [0, {}]",
                u32::MAX
            ));
        }
        tick_interval_ms = parsed_tick;
        has_tick_interval = true;
    }
    if has_on_tick && (!has_tick_interval || tick_interval_ms <= 0) {
        return Err(format!(
            "{logical_path}: evento 'on_tick' exige 'tick_interval_ms' > 0"
        ));
    }

    let mut palette_object = None;
    if let Some(palette_value) = object.get("palette") {
        let parsed_palette = palette_value
            .as_object()
            .ok_or_else(|| format!("{logical_path}: campo 'palette' deve ser objeto JSON"))?;
        for (palette_key, palette_entry) in parsed_palette {
            if palette_key.is_empty() || palette_key.len() > STRUCTURE_KEY_CAPACITY {
                return Err(format!(
                    "{logical_path}: chave de 'palette' '{palette_key}' deve ter entre 1 e {STRUCTURE_KEY_CAPACITY} bytes"
                ));
            }
            if palette_entry.as_str().is_none_or(str::is_empty) {
                return Err(format!(
                    "{logical_path}: 'palette[\"{palette_key}\"]' deve ser string não vazia"
                ));
            }
        }
        palette_object = Some(parsed_palette);
    }

    if let Some(params_value) = object.get("params") {
        let params_object = params_value
            .as_object()
            .ok_or_else(|| format!("{logical_path}: campo 'params' deve ser objeto JSON"))?;
        for (param_key, param_entry) in params_object {
            if param_key.is_empty() || param_key.len() > STRUCTURE_KEY_CAPACITY {
                return Err(format!(
                    "{logical_path}: chave de 'params' '{param_key}' deve ter entre 1 e {STRUCTURE_KEY_CAPACITY} bytes"
                ));
            }
            if !param_entry.is_number() {
                return Err(format!(
                    "{logical_path}: 'params[\"{param_key}\"]' deve ser numérico"
                ));
            }
        }
    }

    if kind_name == "wfc" {
        let rules: WfcRules = serde_json::from_value(parsed_value.clone())
            .map_err(|error| format!("{logical_path}: regras 'wfc' inválidas: {error}"))?;
        rules
            .validate()
            .map_err(|error| format!("{logical_path}: {error}"))?;
        return Ok(());
    }

    if kind_name == "static" {
        if let Some(handler_value) = object.get("handler")
            && !handler_value.is_null()
            && handler_value.as_str().is_none_or(str::is_empty)
        {
            return Err(format!(
                "{logical_path}: campo 'handler' em estrutura 'static' deve ser string não vazia"
            ));
        }
        if object.contains_key("max_extents") {
            return Err(format!(
                "{logical_path}: estrutura 'static' não deve declarar 'max_extents'"
            ));
        }
        let size_value = object
            .get("size")
            .ok_or_else(|| format!("{logical_path}: estrutura 'static' exige campo 'size'"))?;
        let size = parse_structure_ivec3(logical_path, "size", size_value)?;
        validate_structure_bounds(logical_path, "size", size)?;

        let layers_value = object.get("layers_y");
        let voxels_value = object.get("voxels");
        if layers_value.is_some() == voxels_value.is_some() {
            return Err(format!(
                "{logical_path}: estrutura 'static' deve declarar exatamente um entre 'layers_y' ou 'voxels'"
            ));
        }
        if let Some(layers) = layers_value {
            validate_structure_layers_y(logical_path, size, layers, palette_object)?;
        } else if let Some(voxels) = voxels_value {
            validate_structure_voxels(logical_path, size, voxels)?;
        }
    } else {
        if object.contains_key("layers_y") {
            return Err(format!(
                "{logical_path}: estrutura 'procedural' não deve declarar 'layers_y'"
            ));
        }
        if object.contains_key("voxels") {
            return Err(format!(
                "{logical_path}: estrutura 'procedural' não deve declarar 'voxels'"
            ));
        }
        if object.contains_key("size") {
            return Err(format!(
                "{logical_path}: estrutura 'procedural' não deve declarar 'size' (use 'max_extents')"
            ));
        }
        if object
            .get("handler")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err(format!(
                "{logical_path}: estrutura 'procedural' exige campo 'handler' não vazio"
            ));
        }
        let extents_value = object.get("max_extents").ok_or_else(|| {
            format!("{logical_path}: estrutura 'procedural' exige campo 'max_extents'")
        })?;
        let max_extents = parse_structure_ivec3(logical_path, "max_extents", extents_value)?;
        validate_structure_bounds(logical_path, "max_extents", max_extents)?;
    }
    Ok(())
}

fn validate_structure_bounds(
    logical_path: &str,
    field_name: &str,
    dimensions: [i32; 3],
) -> Result<(), String> {
    if dimensions[0] <= 0 || dimensions[1] <= 0 || dimensions[2] <= 0 {
        return Err(format!(
            "{logical_path}: '{field_name}' {dimensions:?} deve ter dimensões positivas"
        ));
    }
    if dimensions[0] > MAX_STRUCTURE_EXTENT_XZ
        || dimensions[2] > MAX_STRUCTURE_EXTENT_XZ
        || dimensions[1] > MAX_STRUCTURE_EXTENT_Y
    {
        return Err(format!(
            "{logical_path}: '{field_name}' {dimensions:?} excede limite máximo [{MAX_STRUCTURE_EXTENT_XZ}, {MAX_STRUCTURE_EXTENT_Y}, {MAX_STRUCTURE_EXTENT_XZ}]"
        ));
    }
    Ok(())
}

fn validate_vegetation_json(logical_path: &str, data: &[u8]) -> Result<(), String> {
    let parsed_value: Value = serde_json::from_slice(data)
        .map_err(|error| format!("{logical_path}: JSON inválido ({error})"))?;
    let object = parsed_value.as_object().ok_or_else(|| {
        format!("{logical_path}: espécie de vegetação deve ser um objeto JSON")
    })?;
    let species_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            format!("{logical_path}: espécie de vegetação deve declarar campo 'name' não vazio")
        })?;
    if species_name.contains(':') {
        return Err(format!(
            "{logical_path}: 'name' de espécie ('{species_name}') não pode conter ':' (use overrides/)"
        ));
    }
    let has_block = object.contains_key("block");
    let has_structure = object.contains_key("structure");
    if has_block == has_structure {
        return Err(format!(
            "{logical_path}: espécie deve declarar exatamente um entre 'block' ou 'structure'"
        ));
    }
    let target_field = if has_block { "block" } else { "structure" };
    if object
        .get(target_field)
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        return Err(format!(
            "{logical_path}: campo '{target_field}' deve ser string não vazia"
        ));
    }
    Ok(())
}

fn validate_ore_json(logical_path: &str, data: &[u8]) -> Result<(), String> {
    let parsed_value: Value = serde_json::from_slice(data)
        .map_err(|error| format!("{logical_path}: JSON inválido ({error})"))?;
    let object = parsed_value
        .as_object()
        .ok_or_else(|| format!("{logical_path}: regra de minério deve ser um objeto JSON"))?;
    let ore_name = object
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            format!("{logical_path}: regra de minério deve declarar campo 'name' não vazio")
        })?;
    if ore_name.contains(':') {
        return Err(format!(
            "{logical_path}: 'name' de minério ('{ore_name}') não pode conter ':' (use overrides/)"
        ));
    }
    if object
        .get("block")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        return Err(format!(
            "{logical_path}: regra de minério deve declarar campo 'block' não vazio"
        ));
    }
    Ok(())
}

fn parse_structure_ivec3(
    logical_path: &str,
    field_name: &str,
    value: &Value,
) -> Result<[i32; 3], String> {
    let array = value.as_array().filter(|items| items.len() == 3).ok_or_else(|| {
        format!("{logical_path}: campo '{field_name}' deve ser array [x, y, z] de 3 inteiros")
    })?;
    let mut result = [0i32; 3];
    for component_index in 0..3 {
        let integer_value = json_integer(&array[component_index]).ok_or_else(|| {
            format!("{logical_path}: '{field_name}[{component_index}]' deve ser inteiro válido")
        })?;
        if integer_value < i64::from(i32::MIN) || integer_value > i64::from(i32::MAX) {
            return Err(format!(
                "{logical_path}: '{field_name}[{component_index}]' deve ser inteiro válido"
            ));
        }
        result[component_index] = integer_value as i32;
    }
    Ok(result)
}

fn validate_structure_layers_y(
    logical_path: &str,
    size: [i32; 3],
    layers_value: &Value,
    palette_object: Option<&serde_json::Map<String, Value>>,
) -> Result<(), String> {
    let layers_array = layers_value
        .as_array()
        .filter(|items| items.len() == size[1] as usize)
        .ok_or_else(|| {
            format!(
                "{logical_path}: 'layers_y' deve ser array com comprimento {} (size.y)",
                size[1]
            )
        })?;
    for (layer_y_index, layer_value) in layers_array.iter().enumerate() {
        let rows_array = layer_value
            .as_array()
            .filter(|items| items.len() == size[2] as usize)
            .ok_or_else(|| {
                format!(
                    "{logical_path}: 'layers_y[{layer_y_index}]' deve ser array com comprimento {} (size.z)",
                    size[2]
                )
            })?;
        for (row_z_index, row_value) in rows_array.iter().enumerate() {
            if let Some(row_string) = row_value.as_str() {
                if row_string.len() != size[0] as usize {
                    return Err(format!(
                        "{logical_path}: 'layers_y[{layer_y_index}][{row_z_index}]' tem comprimento {} (esperado size.x = {})",
                        row_string.len(),
                        size[0]
                    ));
                }
                for column_x_index in 0..size[0] as usize {
                    let symbol = &row_string[column_x_index..column_x_index + 1];
                    if symbol == " " || symbol == "." {
                        continue;
                    }
                    if palette_object.is_none_or(|palette| !palette.contains_key(symbol)) {
                        return Err(format!(
                            "{logical_path}: símbolo '{symbol}' em 'layers_y[{layer_y_index}][{row_z_index}][{column_x_index}]' não declarado em 'palette'"
                        ));
                    }
                }
            } else if let Some(row_cells) = row_value.as_array() {
                if row_cells.len() != size[0] as usize {
                    return Err(format!(
                        "{logical_path}: 'layers_y[{layer_y_index}][{row_z_index}]' tem {} células (esperado size.x = {})",
                        row_cells.len(),
                        size[0]
                    ));
                }
                for (column_x_index, cell_value) in row_cells.iter().enumerate() {
                    if !cell_value.is_string() {
                        return Err(format!(
                            "{logical_path}: 'layers_y[{layer_y_index}][{row_z_index}][{column_x_index}]' deve ser string"
                        ));
                    }
                }
            } else {
                return Err(format!(
                    "{logical_path}: 'layers_y[{layer_y_index}][{row_z_index}]' deve ser string ou array de strings"
                ));
            }
        }
    }
    Ok(())
}

fn validate_structure_voxels(
    logical_path: &str,
    size: [i32; 3],
    voxels_value: &Value,
) -> Result<(), String> {
    let voxels_array = voxels_value
        .as_array()
        .ok_or_else(|| format!("{logical_path}: campo 'voxels' deve ser array"))?;
    for (voxel_index, voxel_entry) in voxels_array.iter().enumerate() {
        let voxel_object = voxel_entry.as_object().ok_or_else(|| {
            format!("{logical_path}: 'voxels[{voxel_index}]' deve ser objeto JSON")
        })?;
        let coordinate = if let Some(pos_value) = voxel_object.get("pos") {
            parse_structure_ivec3(logical_path, &format!("voxels[{voxel_index}].pos"), pos_value)?
        } else {
            let x_value = voxel_object.get("x").ok_or_else(|| {
                format!("{logical_path}: 'voxels[{voxel_index}]' deve declarar 'pos' ou ('x', 'y', 'z')")
            })?;
            let y_value = voxel_object.get("y").ok_or_else(|| {
                format!("{logical_path}: 'voxels[{voxel_index}]' deve declarar 'pos' ou ('x', 'y', 'z')")
            })?;
            let z_value = voxel_object.get("z").ok_or_else(|| {
                format!("{logical_path}: 'voxels[{voxel_index}]' deve declarar 'pos' ou ('x', 'y', 'z')")
            })?;
            let coord_x = json_integer(x_value).ok_or_else(|| {
                format!("{logical_path}: coordenadas em 'voxels[{voxel_index}]' devem ser inteiros")
            })?;
            let coord_y = json_integer(y_value).ok_or_else(|| {
                format!("{logical_path}: coordenadas em 'voxels[{voxel_index}]' devem ser inteiros")
            })?;
            let coord_z = json_integer(z_value).ok_or_else(|| {
                format!("{logical_path}: coordenadas em 'voxels[{voxel_index}]' devem ser inteiros")
            })?;
            if coord_x < i64::from(i32::MIN)
                || coord_x > i64::from(i32::MAX)
                || coord_y < i64::from(i32::MIN)
                || coord_y > i64::from(i32::MAX)
                || coord_z < i64::from(i32::MIN)
                || coord_z > i64::from(i32::MAX)
            {
                return Err(format!(
                    "{logical_path}: coordenadas em 'voxels[{voxel_index}]' devem ser inteiros"
                ));
            }
            [coord_x as i32, coord_y as i32, coord_z as i32]
        };

        if coordinate[0] < 0
            || coordinate[0] >= size[0]
            || coordinate[1] < 0
            || coordinate[1] >= size[1]
            || coordinate[2] < 0
            || coordinate[2] >= size[2]
        {
            return Err(format!(
                "{logical_path}: coordenada {coordinate:?} em 'voxels[{voxel_index}]' fora dos limites de 'size' {size:?}"
            ));
        }
        if voxel_object
            .get("block")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err(format!(
                "{logical_path}: 'voxels[{voxel_index}]' exige campo 'block' string não vazio"
            ));
        }
    }
    Ok(())
}

fn json_integer(value: &Value) -> Option<i64> {
    if let Some(integer_value) = value.as_i64() {
        return Some(integer_value);
    }
    if let Some(float_value) = value.as_f64()
        && (-9_007_199_254_740_992.0..=9_007_199_254_740_992.0).contains(&float_value)
        && float_value.trunc() == float_value
    {
        return Some(float_value as i64);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vox_mod_cli_matches_core_vmod_byte_exact() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let core_dir = workspace_root.join("mods/core");
        let reference_vmod = workspace_root.join("bin/mods/core.vmod");
        if !core_dir.is_dir() || !reference_vmod.is_file() {
            return;
        }
        let temp_output =
            std::env::temp_dir().join(format!("vox_mod_cli_test_{}.vmod", std::process::id()));
        compile_mod_directory(&core_dir, &temp_output).expect("compilar mods/core");
        let generated = fs::read(&temp_output).expect("ler vmod gerado");
        let _ = fs::remove_file(&temp_output);
        let expected = fs::read(&reference_vmod).expect("ler bin/mods/core.vmod");
        assert_eq!(generated.len(), expected.len());
        assert_eq!(generated, expected);
    }

    #[test]
    fn packs_mod_with_ore_json_entry() {
        let temp_root =
            std::env::temp_dir().join(format!("vox_mod_cli_ore_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_root);
        let mod_dir = temp_root.join("mod");
        let ores_dir = mod_dir.join("ores");
        fs::create_dir_all(&ores_dir).expect("criar ores dir");
        fs::write(
            mod_dir.join("mod.json"),
            r#"{"id":"ore_test","version":"0.1.0","dependencies":[]}"#,
        )
        .expect("gravar mod.json");
        fs::write(
            ores_dir.join("iron.json"),
            r#"{"name":"iron_ore","block":"iron_ore_block","veins_per_chunk":6,"vein_size":{"min":3,"max":8}}"#,
        )
        .expect("gravar iron.json");
        let output_path = temp_root.join("ore_test.vmod");
        compile_mod_directory(&mod_dir, &output_path).expect("compilar mod com minério");
        let archive =
            vmod_decode(&fs::read(&output_path).expect("ler vmod")).expect("decodificar vmod");
        let _ = fs::remove_dir_all(&temp_root);
        assert!(
            archive
                .entries
                .iter()
                .any(|entry| entry.kind == VmodEntryKind::OreJson
                    && entry.path == "ores/iron.json")
        );
    }

    #[test]
    fn sounds_format_collects_every_audio_folder_once() {
        let temp_root =
            std::env::temp_dir().join(format!("vox_mod_cli_sound_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_root);
        let mod_dir = temp_root.join("mod");
        for folder in ["sounds/materials", "sounds/patches", "sounds/zones"] {
            fs::create_dir_all(mod_dir.join(folder)).expect("criar pasta");
        }
        for (path, content) in [
            ("mod.json", r#"{"id":"sound_test","version":"0.1.0"}"#),
            (
                "sounds/passo.json",
                r#"{"event":"block.step","layers":[{"patch":"toc"}]}"#,
            ),
            (
                "sounds/materials/pedra.json",
                r#"{"blocks":["stone"],"absorption":0.1,"transmission":0.1,"lowpass_hz":500,"reflectivity":0.9}"#,
            ),
            (
                "sounds/patches/toc.json",
                r#"{"kind":"modal","modes":[{"frequency":200,"decay_seconds":0.1,"gain":1}]}"#,
            ),
            ("sounds/zones/gruta.json", r#"{"match":{"underground":true}}"#),
            ("sounds/CREDITOS.md", "ignorado"),
        ] {
            fs::write(mod_dir.join(path), content).expect("gravar arquivo");
        }
        let output_path = temp_root.join("sound_test.vmod");
        compile_mod_directory(&mod_dir, &output_path).expect("compilar mod com sons");
        let archive =
            vmod_decode(&fs::read(&output_path).expect("ler vmod")).expect("decodificar vmod");
        let _ = fs::remove_dir_all(&temp_root);
        let kinds: Vec<VmodEntryKind> = archive.entries.iter().map(|entry| entry.kind).collect();
        assert_eq!(
            kinds,
            vec![
                VmodEntryKind::Manifest,
                VmodEntryKind::AcousticMaterialJson,
                VmodEntryKind::SoundJson,
                VmodEntryKind::SoundPatchJson,
                VmodEntryKind::AudioZoneJson,
            ]
        );
    }
}
