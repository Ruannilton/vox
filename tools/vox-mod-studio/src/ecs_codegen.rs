use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::ecs_model::{
    ComponentFieldKind, ComponentFieldSpec, ComponentSchemaAsset, EventFilterKind,
    MAX_ECS_COMPONENT_SIZE_BYTES, MAX_ECS_QUERY_COLUMNS, QueryAccessMode, SystemSchemaAsset,
    SystemStageSpec, find_native_event,
};

pub const MAX_QUERY_FILTERS: usize = 4;

const BUILTIN_ECS_MESSAGES: &[(&str, &str)] = &[
    ("vox:block_placed", "BlockPlacedMessage"),
    ("vox:block_broken", "BlockBrokenMessage"),
    ("vox:neighbor_changed", "NeighborChangedMessage"),
    ("vox:chunk_loaded", "ChunkLoadedMessage"),
    ("vox:chunk_unloaded", "ChunkUnloadedMessage"),
    ("vox:structure_spawned", "StructureSpawnedMessage"),
    ("vox:structure_unloaded", "StructureUnloadedMessage"),
    ("vox:structure_voxel_broken", "StructureVoxelBrokenMessage"),
    (
        "vox:structure_voxel_replaced",
        "StructureVoxelReplacedMessage",
    ),
    ("vox:random_voxel_tick", "RandomVoxelTickMessage"),
    ("vox:random_surface_tick", "RandomSurfaceTickMessage"),
    ("vox:random_mob_tick", "RandomMobTickMessage"),
    ("vox:random_structure_tick", "RandomStructureTickMessage"),
    ("vox:random_chunk_tick", "RandomChunkTickMessage"),
];

pub fn generate_edit_guard_snippet(event_kind: &str, fn_name: &str) -> String {
    let builder = if event_kind == "before_block_break" {
        "on_before_block_break"
    } else {
        "on_before_block_place"
    };
    format!(
        "fn {fn_name}(event: &{event_type}) -> EditGuardVerdict {{\n    let _ = event;\n    EditGuardVerdict::allow()\n}}\n\napp.{builder}().run({fn_name});\n",
        event_type = if event_kind == "before_block_break" {
            "BeforeBlockBreakEvent"
        } else {
            "BeforeBlockPlaceEvent"
        }
    )
}

pub struct RustEcsGenerator;

pub trait EcsCodeGenerator {
    fn language_id(&self) -> &'static str;
    fn file_extension(&self) -> &'static str;
    fn generate_mod_source(
        &self,
        mod_id: &str,
        components: &[ComponentSchemaAsset],
        systems: &[SystemSchemaAsset],
        native_catalog: &[ComponentSchemaAsset],
    ) -> Result<String, String>;
}

impl EcsCodeGenerator for RustEcsGenerator {
    fn language_id(&self) -> &'static str {
        "rust"
    }

    fn file_extension(&self) -> &'static str {
        "rs"
    }

    fn generate_mod_source(
        &self,
        mod_id: &str,
        components: &[ComponentSchemaAsset],
        systems: &[SystemSchemaAsset],
        native_catalog: &[ComponentSchemaAsset],
    ) -> Result<String, String> {
        let mut catalog: Vec<ComponentSchemaAsset> = Vec::new();
        catalog.extend(native_catalog.iter().cloned());
        catalog.extend(components.iter().cloned());

        let mut catalog_by_id: BTreeMap<&str, &ComponentSchemaAsset> = BTreeMap::new();
        for schema in &catalog {
            catalog_by_id.insert(schema.id.as_str(), schema);
        }

        let mut errors = Vec::new();
        for component in components {
            let (_, total_size, _, _) = component.sorted_fields_and_layout();
            if total_size > MAX_ECS_COMPONENT_SIZE_BYTES {
                errors.push(format!(
                    "Componente '{}' excede {} bytes ({} bytes).",
                    component.id, MAX_ECS_COMPONENT_SIZE_BYTES, total_size
                ));
            }
        }
        for system in systems {
            for issue in validate_system_query(system, &catalog) {
                errors.push(format!("Sistema '{}': {}", system.id, issue));
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }

        let mut imports: BTreeSet<String> = BTreeSet::new();
        imports.insert("export_mod".to_string());
        imports.insert("log".to_string());
        imports.insert("App".to_string());
        imports.insert("Commands".to_string());
        imports.insert("Component".to_string());
        imports.insert("Pod".to_string());
        imports.insert("Query".to_string());
        imports.insert("Res".to_string());
        imports.insert("Stage".to_string());
        imports.insert("Time".to_string());
        imports.insert("Zeroable".to_string());

        let mut registered_components: BTreeSet<String> = BTreeSet::new();
        let mut registered_messages: BTreeSet<String> = BTreeSet::new();
        let mut needs_world_info = false;
        let mut needs_entity_id = false;
        let mut needs_vox_bool = false;
        let mut needs_with = false;
        let mut needs_without = false;
        let mut needs_msg_reader = false;
        let mut needs_msg_writer = false;

        for component in components {
            let struct_name = resolve_struct_name(component);
            registered_components.insert(struct_name);
            for field in &component.fields {
                if field.kind == ComponentFieldKind::Bool {
                    needs_vox_bool = true;
                }
            }
        }

        for system in systems {
            if system.include_entity_id {
                needs_entity_id = true;
            }
            let message_type = resolve_system_message_type(system);
            if let Some(msg_ty) = message_type {
                imports.insert(msg_ty.to_string());
                registered_messages.insert(msg_ty.to_string());
                needs_msg_reader = true;
                needs_msg_writer = true;
            } else {
                needs_world_info = true;
            }
            for col in &system.query {
                let Some(schema) = catalog_by_id.get(col.component.as_str()) else {
                    continue;
                };
                let struct_name = resolve_struct_name(schema);
                let is_local = components.iter().any(|c| c.id == schema.id);
                if !is_local {
                    imports.insert(struct_name.clone());
                }
                registered_components.insert(struct_name);
                match col.access {
                    QueryAccessMode::With => needs_with = true,
                    QueryAccessMode::Without => needs_without = true,
                    QueryAccessMode::Read | QueryAccessMode::Write => {}
                }
            }
        }

        if needs_world_info {
            imports.insert("WorldInfo".to_string());
        }
        if needs_entity_id {
            imports.insert("EntityId".to_string());
        }
        if needs_vox_bool {
            imports.insert("VoxBool".to_string());
        }
        if needs_with {
            imports.insert("With".to_string());
        }
        if needs_without {
            imports.insert("Without".to_string());
        }
        if needs_msg_reader {
            imports.insert("MessageReader".to_string());
        }
        if needs_msg_writer {
            imports.insert("MessageWriter".to_string());
        }

        let mut out = String::new();
        let imports_list: Vec<String> = imports.into_iter().collect();
        out.push_str(&format!("use vox_mod_sdk::{{{}}};\n\n", imports_list.join(", ")));

        for component in components {
            write_component_definition(&mut out, component);
        }

        for system in systems {
            write_system_function(&mut out, system, &catalog_by_id);
        }

        out.push_str("fn init(app: &mut App) {\n");
        for comp_name in &registered_components {
            out.push_str(&format!("    app.register_component::<{comp_name}>();\n"));
        }
        for msg_name in &registered_messages {
            out.push_str(&format!("    app.register_message::<{msg_name}>();\n"));
        }
        for system in systems {
            out.push_str(&format_system_registration_stmt(system, &catalog_by_id));
        }
        out.push_str(&format!(
            "    log::info(\"{mod_id}: modulo ECS inicializado\");\n"
        ));
        out.push_str("}\n\nexport_mod!(init);\n");

        Ok(out)
    }
}

pub fn fnv1a_64_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3u64);
    }
    hash
}

pub fn fnv1a_64_str(source: &str) -> u64 {
    fnv1a_64_bytes(source.as_bytes())
}

pub fn is_source_manually_edited(
    current_source: &str,
    last_generated_hash: Option<u64>,
    freshly_generated: &str,
) -> bool {
    if current_source.trim().is_empty() {
        return false;
    }
    let current_hash = fnv1a_64_str(current_source);
    let expected_hash = last_generated_hash.unwrap_or_else(|| fnv1a_64_str(freshly_generated));
    current_hash != expected_hash
}

pub fn builtin_ecs_message_options() -> Vec<(String, String)> {
    BUILTIN_ECS_MESSAGES
        .iter()
        .map(|(id, rust_name)| (id.to_string(), format!("{id} ({rust_name})")))
        .collect()
}

pub fn generate_single_system_function(
    system: &SystemSchemaAsset,
    catalog: &[ComponentSchemaAsset],
) -> Result<String, String> {
    let issues = validate_system_query(system, catalog);
    if !issues.is_empty() {
        return Err(format!("Sistema '{}': {}", system.id, issues.join("\n")));
    }
    let mut catalog_by_id: BTreeMap<&str, &ComponentSchemaAsset> = BTreeMap::new();
    for schema in catalog {
        catalog_by_id.insert(schema.id.as_str(), schema);
    }
    let mut out = String::new();
    write_system_function(&mut out, system, &catalog_by_id);
    Ok(out.trim_end().to_string())
}

pub fn regenerate_mod_source_preserving_user_code(
    full_source: &str,
    mod_id: &str,
    components: &[ComponentSchemaAsset],
    systems: &[SystemSchemaAsset],
    native_catalog: &[ComponentSchemaAsset],
) -> Result<String, String> {
    if full_source.trim().is_empty() {
        return RustEcsGenerator.generate_mod_source(
            mod_id,
            components,
            systems,
            native_catalog,
        );
    }

    let (catalog, imports, registered_components, registered_messages) =
        collect_mod_requirements(components, systems, native_catalog)?;

    let mut catalog_by_id: BTreeMap<&str, &ComponentSchemaAsset> = BTreeMap::new();
    for schema in &catalog {
        catalog_by_id.insert(schema.id.as_str(), schema);
    }

    let mut updated = merge_vox_mod_sdk_imports(full_source, &imports);
    updated = sync_components_in_source(&updated, components);

    for system in systems {
        let new_signature = format_system_signature(system, &catalog_by_id);
        if let Some((fn_start, body_brace_start, _)) = find_rust_fn_parts(&updated, &system.fn_name)
        {
            let replacement = format!("{new_signature} ");
            updated = replace_span(&updated, fn_start, body_brace_start, &replacement);
        } else {
            let mut stub = String::new();
            write_system_function(&mut stub, system, &catalog_by_id);
            updated = insert_before_init_or_export(&updated, stub.trim_end());
        }
    }

    let mut new_init = String::from("fn init(app: &mut App) {\n");
    for comp_name in &registered_components {
        new_init.push_str(&format!("    app.register_component::<{comp_name}>();\n"));
    }
    for msg_name in &registered_messages {
        new_init.push_str(&format!("    app.register_message::<{msg_name}>();\n"));
    }
    for system in systems {
        new_init.push_str(&format_system_registration_stmt(system, &catalog_by_id));
    }
    new_init.push_str(&format!(
        "    log::info(\"{mod_id}: modulo ECS inicializado\");\n"
    ));
    new_init.push('}');

    if let Some((init_start, init_end)) = find_rust_fn_span(&updated, "init") {
        updated = replace_span(&updated, init_start, init_end, &new_init);
    } else if let Some(export_pos) = updated.rfind("export_mod!(") {
        updated.insert_str(export_pos, &format!("{new_init}\n\n"));
    } else {
        updated.push_str(&format!("\n\n{new_init}\n\nexport_mod!(init);\n"));
    }

    if !updated.contains("export_mod!(") {
        updated.push_str("\n\nexport_mod!(init);\n");
    }

    Ok(updated)
}

pub fn sync_ecs_components_in_source(
    full_source: &str,
    mod_id: &str,
    components: &[ComponentSchemaAsset],
    systems: &[SystemSchemaAsset],
    native_catalog: &[ComponentSchemaAsset],
) -> Result<String, String> {
    if full_source.trim().is_empty() {
        return RustEcsGenerator.generate_mod_source(mod_id, components, systems, native_catalog);
    }
    let mut required_imports: BTreeSet<String> = BTreeSet::new();
    required_imports.insert("Component".to_string());
    required_imports.insert("Pod".to_string());
    required_imports.insert("Zeroable".to_string());
    let mut required_components: BTreeSet<String> = BTreeSet::new();
    for component in components {
        required_components.insert(resolve_struct_name(component));
        for field in &component.fields {
            if field.kind == ComponentFieldKind::Bool {
                required_imports.insert("VoxBool".to_string());
            }
        }
    }
    let mut updated = merge_vox_mod_sdk_imports(full_source, &required_imports);
    updated = sync_components_in_source(&updated, components);
    updated = ensure_init_registrations(&updated, &required_components, &BTreeSet::new());
    Ok(updated)
}

fn sync_components_in_source(source: &str, components: &[ComponentSchemaAsset]) -> String {
    let mut updated = source.to_string();
    for component in components {
        let struct_name = resolve_struct_name(component);
        let enum_consts = format_component_enum_consts(component);
        if let Some((struct_start, struct_end)) = find_rust_struct_span(&updated, &struct_name) {
            let new_struct = format_component_struct_only(component);
            updated = replace_span(&updated, struct_start, struct_end, &new_struct);

            let new_default = format_component_default_impl(component);
            if let Some((impl_start, impl_end)) = find_rust_impl_default_span(&updated, &struct_name)
            {
                if let Some(default_code) = new_default {
                    updated = replace_span(&updated, impl_start, impl_end, &default_code);
                } else {
                    let remove_end = trim_trailing_newlines(&updated, impl_end);
                    updated = replace_span(&updated, impl_start, remove_end, "");
                }
            } else if let Some(default_code) = new_default
                && let Some((_, new_struct_end)) = find_rust_struct_span(&updated, &struct_name)
            {
                let insert_text = format!("\n\n{default_code}");
                updated.insert_str(new_struct_end, &insert_text);
            }

            if !enum_consts.is_empty()
                && let Some((const_insert_pos, _)) = find_rust_struct_span(&updated, &struct_name)
            {
                let mut missing = String::new();
                for line in enum_consts {
                    if !updated.contains(line.trim()) {
                        missing.push_str(&line);
                    }
                }
                if !missing.is_empty() {
                    updated.insert_str(const_insert_pos, &missing);
                }
            }
        } else {
            let mut def = String::new();
            write_component_definition(&mut def, component);
            updated = insert_before_first_fn_or_export(&updated, &def);
        }
    }
    updated
}

pub fn regenerate_single_system_in_source(
    full_source: &str,
    mod_id: &str,
    system: &SystemSchemaAsset,
    components: &[ComponentSchemaAsset],
    systems: &[SystemSchemaAsset],
    native_catalog: &[ComponentSchemaAsset],
) -> Result<(String, String), String> {
    let mut catalog: Vec<ComponentSchemaAsset> = Vec::new();
    catalog.extend(native_catalog.iter().cloned());
    catalog.extend(components.iter().cloned());

    let issues = validate_system_query(system, &catalog);
    if !issues.is_empty() {
        return Err(format!("Sistema '{}': {}", system.id, issues.join("\n")));
    }

    if full_source.trim().is_empty() {
        let generated_full = RustEcsGenerator.generate_mod_source(
            mod_id,
            components,
            systems,
            native_catalog,
        )?;
        let generated_fn = generate_single_system_function(system, &catalog)?;
        return Ok((generated_full, generated_fn));
    }

    let mut catalog_by_id: BTreeMap<&str, &ComponentSchemaAsset> = BTreeMap::new();
    for schema in &catalog {
        catalog_by_id.insert(schema.id.as_str(), schema);
    }

    let mut required_imports: BTreeSet<String> = BTreeSet::new();
    required_imports.insert("App".to_string());
    required_imports.insert("Commands".to_string());
    required_imports.insert("Query".to_string());
    required_imports.insert("Res".to_string());
    required_imports.insert("Stage".to_string());
    required_imports.insert("Time".to_string());
    let mut required_components: BTreeSet<String> = BTreeSet::new();
    let mut required_messages: BTreeSet<String> = BTreeSet::new();

    if system.include_entity_id {
        required_imports.insert("EntityId".to_string());
    }
    if let Some(msg_ty) = resolve_system_message_type(system) {
        required_imports.insert(msg_ty.to_string());
        required_imports.insert("MessageReader".to_string());
        required_imports.insert("MessageWriter".to_string());
        required_messages.insert(msg_ty.to_string());
    } else {
        required_imports.insert("WorldInfo".to_string());
    }
    for col in &system.query {
        let Some(schema) = catalog_by_id.get(col.component.as_str()) else {
            continue;
        };
        let struct_name = resolve_struct_name(schema);
        if !components.iter().any(|c| c.id == schema.id) {
            required_imports.insert(struct_name.clone());
        }
        required_components.insert(struct_name);
        match col.access {
            QueryAccessMode::With => {
                required_imports.insert("With".to_string());
            }
            QueryAccessMode::Without => {
                required_imports.insert("Without".to_string());
            }
            QueryAccessMode::Read | QueryAccessMode::Write => {}
        }
    }

    for component in components {
        required_imports.insert("Component".to_string());
        required_imports.insert("Pod".to_string());
        required_imports.insert("Zeroable".to_string());
        required_components.insert(resolve_struct_name(component));
        for field in &component.fields {
            if field.kind == ComponentFieldKind::Bool {
                required_imports.insert("VoxBool".to_string());
            }
        }
    }

    let mut updated = merge_vox_mod_sdk_imports(full_source, &required_imports);
    updated = sync_components_in_source(&updated, components);
    let updated_fn = if let Some((fn_start, body_brace_start, fn_end)) =
        find_rust_fn_parts(&updated, &system.fn_name)
    {
        let new_signature = format_system_signature(system, &catalog_by_id);
        let preserved_body = updated[body_brace_start..fn_end].to_string();
        let replacement = format!("{new_signature} {preserved_body}");
        updated = replace_span(&updated, fn_start, fn_end, &replacement);
        replacement
    } else {
        let generated_fn = generate_single_system_function(system, &catalog)?;
        updated = insert_before_init_or_export(&updated, &generated_fn);
        generated_fn
    };

    updated = ensure_init_registrations(&updated, &required_components, &required_messages);
    let synced = sync_system_registration_in_init(&updated, system, &catalog);
    let fn_name = sanitize_rust_ident(&system.fn_name, "custom_system");
    let final_source = if let Some((init_start, init_end)) = find_rust_fn_span(&synced, "init")
        && !synced[init_start..init_end].contains(&fn_name)
    {
        let register_stmt = format_system_registration_stmt(system, &catalog_by_id);
        let insert_pos = synced[init_start..init_end]
            .find("    log::info(")
            .map(|rel| init_start + rel)
            .unwrap_or_else(|| init_end.saturating_sub(1));
        let mut with_reg = synced;
        with_reg.insert_str(insert_pos, &register_stmt);
        with_reg
    } else {
        synced
    };

    Ok((final_source, updated_fn))
}

pub fn reload_single_system_from_disk_source(
    current_full_source: &str,
    disk_full_source: &str,
    fn_name: &str,
) -> Result<String, String> {
    let Some((disk_start, disk_end)) = find_rust_fn_span(disk_full_source, fn_name) else {
        return Err(format!(
            "A função '{fn_name}' não foi encontrada no arquivo do disco."
        ));
    };
    let disk_fn = &disk_full_source[disk_start..disk_end];
    if let Some((cur_start, cur_end)) = find_rust_fn_span(current_full_source, fn_name) {
        let mut updated =
            String::with_capacity(current_full_source.len() - (cur_end - cur_start) + disk_fn.len());
        updated.push_str(&current_full_source[..cur_start]);
        updated.push_str(disk_fn);
        updated.push_str(&current_full_source[cur_end..]);
        return Ok(updated);
    }
    if current_full_source.trim().is_empty() {
        return Ok(disk_full_source.to_string());
    }
    if let Some(export_pos) = current_full_source.rfind("export_mod!(") {
        let mut buf = String::with_capacity(current_full_source.len() + disk_fn.len() + 4);
        buf.push_str(&current_full_source[..export_pos]);
        if !buf.ends_with("\n\n") {
            if !buf.ends_with('\n') {
                buf.push('\n');
            }
            buf.push('\n');
        }
        buf.push_str(disk_fn);
        buf.push_str("\n\n");
        buf.push_str(&current_full_source[export_pos..]);
        return Ok(buf);
    }
    Ok(format!("{}\n\n{}\n", current_full_source.trim_end(), disk_fn))
}

pub fn find_rust_fn_span(source: &str, fn_name: &str) -> Option<(usize, usize)> {
    find_rust_fn_parts(source, fn_name).map(|(start, _, end)| (start, end))
}

pub fn find_rust_fn_parts(source: &str, fn_name: &str) -> Option<(usize, usize, usize)> {
    if fn_name.is_empty() {
        return None;
    }
    let bytes = source.as_bytes();
    let needle = format!("fn {fn_name}");
    let mut search_from = 0usize;
    while let Some(rel_idx) = source[search_from..].find(&needle) {
        let fn_pos = search_from + rel_idx;
        let line_start = source[..fn_pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let prefix = source[line_start..fn_pos].trim();
        let valid_prefix =
            prefix.is_empty() || prefix == "pub" || prefix == "pub(crate)" || prefix == "pub(super)";
        let after_pos = fn_pos + needle.len();
        let next_char = source[after_pos..].chars().next();
        let valid_suffix = matches!(
            next_char,
            Some('(') | Some('<') | Some(' ') | Some('\t') | Some('\n') | Some('\r')
        );
        if valid_prefix && valid_suffix {
            let mut cursor = after_pos;
            let mut in_string = false;
            let mut in_char = false;
            let mut in_line_comment = false;
            let mut block_comment_depth = 0usize;
            let mut paren_depth = 0usize;
            let mut saw_paren = false;
            let mut brace_depth = 0usize;
            let mut body_brace_start = None;
            while cursor < bytes.len() {
                let b = bytes[cursor];
                let next = bytes.get(cursor + 1).copied();
                if in_line_comment {
                    if b == b'\n' {
                        in_line_comment = false;
                    }
                    cursor += 1;
                    continue;
                }
                if block_comment_depth > 0 {
                    if b == b'/' && next == Some(b'*') {
                        block_comment_depth += 1;
                        cursor += 2;
                        continue;
                    }
                    if b == b'*' && next == Some(b'/') {
                        block_comment_depth -= 1;
                        cursor += 2;
                        continue;
                    }
                    cursor += 1;
                    continue;
                }
                if in_string {
                    if b == b'\\' {
                        cursor += 2;
                        continue;
                    }
                    if b == b'"' {
                        in_string = false;
                    }
                    cursor += 1;
                    continue;
                }
                if in_char {
                    if b == b'\\' {
                        cursor += 2;
                        continue;
                    }
                    if b == b'\'' {
                        in_char = false;
                    }
                    cursor += 1;
                    continue;
                }
                if b == b'/' && next == Some(b'/') {
                    in_line_comment = true;
                    cursor += 2;
                    continue;
                }
                if b == b'/' && next == Some(b'*') {
                    block_comment_depth += 1;
                    cursor += 2;
                    continue;
                }
                if b == b'"' {
                    in_string = true;
                    cursor += 1;
                    continue;
                }
                if b == b'\'' {
                    if bytes.get(cursor + 2) == Some(&b'\'')
                        || (bytes.get(cursor + 1) == Some(&b'\\')
                            && bytes.get(cursor + 3) == Some(&b'\''))
                    {
                        in_char = true;
                    }
                    cursor += 1;
                    continue;
                }
                if body_brace_start.is_none() {
                    if b == b'(' {
                        saw_paren = true;
                        paren_depth += 1;
                    } else if b == b')' && paren_depth > 0 {
                        paren_depth -= 1;
                    } else if b == b'{' && (!saw_paren || paren_depth == 0) {
                        body_brace_start = Some(cursor);
                        brace_depth = 1;
                    } else if b == b';' {
                        break;
                    }
                } else if b == b'{' {
                    brace_depth += 1;
                } else if b == b'}' {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        let end = cursor + 1;
                        let body_start = body_brace_start.unwrap();
                        if source.is_char_boundary(line_start)
                            && source.is_char_boundary(body_start)
                            && source.is_char_boundary(end)
                        {
                            return Some((line_start, body_start, end));
                        }
                        return None;
                    }
                }
                cursor += 1;
            }
        }
        search_from = fn_pos + needle.len();
    }
    None
}

fn find_rust_struct_span(source: &str, struct_name: &str) -> Option<(usize, usize)> {
    if struct_name.is_empty() {
        return None;
    }
    let bytes = source.as_bytes();
    let needle = format!("struct {struct_name}");
    let mut search_from = 0usize;
    while let Some(rel_idx) = source[search_from..].find(&needle) {
        let struct_pos = search_from + rel_idx;
        let line_start = source[..struct_pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let prefix = source[line_start..struct_pos].trim();
        let valid_prefix =
            prefix.is_empty() || prefix == "pub" || prefix == "pub(crate)" || prefix == "pub(super)";
        let after_pos = struct_pos + needle.len();
        let next_char = source[after_pos..].chars().next();
        let valid_suffix = matches!(
            next_char,
            Some('{') | Some(';') | Some(' ') | Some('\t') | Some('\n') | Some('\r') | Some('<')
        );
        if valid_prefix && valid_suffix {
            let mut attr_start = line_start;
            while attr_start > 0 {
                let prev_end = attr_start - 1;
                let prev_start = source[..prev_end].rfind('\n').map(|i| i + 1).unwrap_or(0);
                let prev_trimmed = source[prev_start..prev_end].trim();
                if prev_trimmed.starts_with("#[") {
                    attr_start = prev_start;
                } else {
                    break;
                }
            }
            let mut cursor = after_pos;
            let mut brace_depth = 0usize;
            let mut opened = false;
            while cursor < bytes.len() {
                let b = bytes[cursor];
                if b == b'{' {
                    opened = true;
                    brace_depth += 1;
                } else if b == b'}' && opened {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        return Some((attr_start, cursor + 1));
                    }
                } else if b == b';' && !opened {
                    return Some((attr_start, cursor + 1));
                }
                cursor += 1;
            }
        }
        search_from = struct_pos + needle.len();
    }
    None
}

fn find_rust_impl_default_span(source: &str, struct_name: &str) -> Option<(usize, usize)> {
    let needle = format!("impl Default for {struct_name}");
    let bytes = source.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel_idx) = source[search_from..].find(&needle) {
        let impl_pos = search_from + rel_idx;
        let line_start = source[..impl_pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let after_pos = impl_pos + needle.len();
        let next_char = source[after_pos..].chars().next();
        if matches!(
            next_char,
            Some('{') | Some(' ') | Some('\t') | Some('\n') | Some('\r')
        ) {
            let mut cursor = after_pos;
            let mut brace_depth = 0usize;
            let mut opened = false;
            while cursor < bytes.len() {
                let b = bytes[cursor];
                if b == b'{' {
                    opened = true;
                    brace_depth += 1;
                } else if b == b'}' && opened {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        return Some((line_start, cursor + 1));
                    }
                }
                cursor += 1;
            }
        }
        search_from = impl_pos + needle.len();
    }
    None
}

fn merge_vox_mod_sdk_imports(source: &str, required: &BTreeSet<String>) -> String {
    let needle = "use vox_mod_sdk::";
    let Some(start) = source.find(needle) else {
        let list: Vec<String> = required.iter().cloned().collect();
        return format!("use vox_mod_sdk::{{{}}};\n\n{source}", list.join(", "));
    };
    let Some(rel_semi) = source[start..].find(';') else {
        return source.to_string();
    };
    let end = start + rel_semi + 1;
    let body = source[start + needle.len()..start + rel_semi]
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}');
    let mut merged: BTreeSet<String> = required.clone();
    for item in body.split(',') {
        let trimmed = item.trim();
        if !trimmed.is_empty() {
            merged.insert(trimmed.to_string());
        }
    }
    let list: Vec<String> = merged.into_iter().collect();
    let replacement = format!("use vox_mod_sdk::{{{}}};", list.join(", "));
    replace_span(source, start, end, &replacement)
}

fn ensure_init_registrations(
    source: &str,
    components: &BTreeSet<String>,
    messages: &BTreeSet<String>,
) -> String {
    let Some((init_start, body_brace_start, init_end)) = find_rust_fn_parts(source, "init") else {
        return source.to_string();
    };
    let init_slice = &source[init_start..init_end];
    let mut missing = String::new();
    for comp in components {
        let stmt = format!("    app.register_component::<{comp}>();\n");
        if !init_slice.contains(&format!("register_component::<{comp}>")) {
            missing.push_str(&stmt);
        }
    }
    for msg in messages {
        let stmt = format!("    app.register_message::<{msg}>();\n");
        if !init_slice.contains(&format!("register_message::<{msg}>")) {
            missing.push_str(&stmt);
        }
    }
    if missing.is_empty() {
        return source.to_string();
    }
    let insert_pos = body_brace_start + 1;
    let prefix = if source.as_bytes().get(insert_pos) == Some(&b'\n') {
        insert_pos + 1
    } else {
        insert_pos
    };
    let mut updated = source.to_string();
    updated.insert_str(prefix, &missing);
    updated
}

fn collect_mod_requirements(
    components: &[ComponentSchemaAsset],
    systems: &[SystemSchemaAsset],
    native_catalog: &[ComponentSchemaAsset],
) -> Result<
    (
        Vec<ComponentSchemaAsset>,
        BTreeSet<String>,
        BTreeSet<String>,
        BTreeSet<String>,
    ),
    String,
> {
    let mut catalog: Vec<ComponentSchemaAsset> = Vec::new();
    catalog.extend(native_catalog.iter().cloned());
    catalog.extend(components.iter().cloned());

    let mut catalog_by_id: BTreeMap<&str, &ComponentSchemaAsset> = BTreeMap::new();
    for schema in &catalog {
        catalog_by_id.insert(schema.id.as_str(), schema);
    }

    let mut errors = Vec::new();
    for component in components {
        let (_, total_size, _, _) = component.sorted_fields_and_layout();
        if total_size > MAX_ECS_COMPONENT_SIZE_BYTES {
            errors.push(format!(
                "Componente '{}' excede {} bytes ({} bytes).",
                component.id, MAX_ECS_COMPONENT_SIZE_BYTES, total_size
            ));
        }
    }
    for system in systems {
        for issue in validate_system_query(system, &catalog) {
            errors.push(format!("Sistema '{}': {}", system.id, issue));
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }

    let mut imports: BTreeSet<String> = BTreeSet::new();
    for base in [
        "export_mod",
        "log",
        "App",
        "Commands",
        "Component",
        "Pod",
        "Query",
        "Res",
        "Stage",
        "Time",
        "Zeroable",
    ] {
        imports.insert(base.to_string());
    }

    let mut registered_components: BTreeSet<String> = BTreeSet::new();
    let mut registered_messages: BTreeSet<String> = BTreeSet::new();

    for component in components {
        registered_components.insert(resolve_struct_name(component));
        for field in &component.fields {
            if field.kind == ComponentFieldKind::Bool {
                imports.insert("VoxBool".to_string());
            }
        }
    }
    for system in systems {
        if system.include_entity_id {
            imports.insert("EntityId".to_string());
        }
        if let Some(msg_ty) = resolve_system_message_type(system) {
            imports.insert(msg_ty.to_string());
            imports.insert("MessageReader".to_string());
            imports.insert("MessageWriter".to_string());
            registered_messages.insert(msg_ty.to_string());
        } else {
            imports.insert("WorldInfo".to_string());
        }
        for col in &system.query {
            let Some(schema) = catalog_by_id.get(col.component.as_str()) else {
                continue;
            };
            let struct_name = resolve_struct_name(schema);
            if !components.iter().any(|c| c.id == schema.id) {
                imports.insert(struct_name.clone());
            }
            registered_components.insert(struct_name);
            match col.access {
                QueryAccessMode::With => {
                    imports.insert("With".to_string());
                }
                QueryAccessMode::Without => {
                    imports.insert("Without".to_string());
                }
                QueryAccessMode::Read | QueryAccessMode::Write => {}
            }
        }
    }

    Ok((catalog, imports, registered_components, registered_messages))
}

fn replace_span(source: &str, start: usize, end: usize, replacement: &str) -> String {
    let mut out = String::with_capacity(source.len() - (end - start) + replacement.len());
    out.push_str(&source[..start]);
    out.push_str(replacement);
    out.push_str(&source[end..]);
    out
}

fn trim_trailing_newlines(source: &str, mut end: usize) -> usize {
    let bytes = source.as_bytes();
    while end < bytes.len() && (bytes[end] == b'\n' || bytes[end] == b'\r') {
        end += 1;
    }
    end
}

fn insert_before_first_fn_or_export(source: &str, snippet: &str) -> String {
    let pos = source
        .find("\nfn ")
        .map(|i| i + 1)
        .or_else(|| source.rfind("export_mod!("))
        .unwrap_or(source.len());
    let mut out = String::with_capacity(source.len() + snippet.len() + 4);
    out.push_str(&source[..pos]);
    if !out.is_empty() && !out.ends_with("\n\n") {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(snippet.trim_end());
    out.push_str("\n\n");
    out.push_str(&source[pos..]);
    out
}

fn insert_before_init_or_export(source: &str, snippet: &str) -> String {
    let pos = find_rust_fn_span(source, "init")
        .map(|(start, _)| start)
        .or_else(|| source.rfind("export_mod!("))
        .unwrap_or(source.len());
    let mut out = String::with_capacity(source.len() + snippet.len() + 4);
    out.push_str(&source[..pos]);
    if !out.is_empty() && !out.ends_with("\n\n") {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(snippet.trim_end());
    out.push_str("\n\n");
    out.push_str(&source[pos..]);
    out
}

pub fn format_native_system_signature_preview(
    system: &SystemSchemaAsset,
    catalog: &[ComponentSchemaAsset],
) -> String {
    let mut catalog_by_id: BTreeMap<&str, &ComponentSchemaAsset> = BTreeMap::new();
    for schema in catalog {
        catalog_by_id.insert(schema.id.as_str(), schema);
    }
    let fn_name = sanitize_rust_ident(&system.fn_name, "native_system");
    let mut query_types = Vec::new();
    if system.include_entity_id {
        query_types.push("EntityId".to_string());
    }
    for col in &system.query {
        let struct_name = catalog_by_id
            .get(col.component.as_str())
            .map(|schema| resolve_struct_name(schema))
            .unwrap_or_else(|| col.component.clone());
        match col.access {
            QueryAccessMode::Read => query_types.push(format!("&{struct_name}")),
            QueryAccessMode::Write => query_types.push(format!("&mut {struct_name}")),
            QueryAccessMode::With => query_types.push(format!("With<{struct_name}>")),
            QueryAccessMode::Without => query_types.push(format!("Without<{struct_name}>")),
        }
    }
    let stage = system.stage.display_label();
    let mut out = format!(
        "#[system(id = \"{}\", stage = \"{}\")]\npub fn {fn_name}(\n    query: Query<(\n",
        system.id, stage
    );
    for ty in query_types {
        out.push_str(&format!("        {ty},\n"));
    }
    out.push_str("    )>,\n) {\n    unimplemented!(\"Implementado nativamente na Vox Engine\")\n}\n");
    out
}

pub fn validate_system_query(
    system: &SystemSchemaAsset,
    catalog: &[ComponentSchemaAsset],
) -> Vec<String> {
    let mut issues = Vec::new();
    if system.query.len() > MAX_ECS_QUERY_COLUMNS {
        issues.push(format!(
            "Query possui {} colunas (limite máximo: {}).",
            system.query.len(),
            MAX_ECS_QUERY_COLUMNS
        ));
    }

    let mut filter_count = 0usize;
    let mut read_seen: BTreeSet<&str> = BTreeSet::new();
    let mut write_seen: BTreeSet<&str> = BTreeSet::new();

    for col in &system.query {
        if !catalog.iter().any(|schema| schema.id == col.component) {
            issues.push(format!(
                "Componente '{}' não encontrado no catálogo.",
                col.component
            ));
        }
        match col.access {
            QueryAccessMode::Read => {
                if write_seen.contains(col.component.as_str()) {
                    issues.push(format!(
                        "Conflito de aliasing: '{}' já está marcado como mutável.",
                        col.component
                    ));
                }
                if !read_seen.insert(col.component.as_str()) {
                    issues.push(format!(
                        "Componente '{}' duplicado na query.",
                        col.component
                    ));
                }
            }
            QueryAccessMode::Write => {
                if read_seen.contains(col.component.as_str())
                    || write_seen.contains(col.component.as_str())
                {
                    issues.push(format!(
                        "Conflito de aliasing em '{}': acesso mutável conflita com outra coluna.",
                        col.component
                    ));
                }
                write_seen.insert(col.component.as_str());
            }
            QueryAccessMode::With | QueryAccessMode::Without => {
                filter_count += 1;
            }
        }
    }

    if filter_count > MAX_QUERY_FILTERS {
        issues.push(format!(
            "Query possui {} filtros With/Without (máximo suportado pela SDK: {}).",
            filter_count, MAX_QUERY_FILTERS
        ));
    }

    if let Some(msg_read) = system.message_read.as_deref()
        && !msg_read.is_empty()
        && message_rust_type(msg_read).is_none()
    {
        issues.push(format!("Mensagem lida '{}' desconhecida.", msg_read));
    }
    if let Some(msg_write) = system.message_write.as_deref()
        && !msg_write.is_empty()
        && message_rust_type(msg_write).is_none()
    {
        issues.push(format!("Mensagem escrita '{}' desconhecida.", msg_write));
    }
    if let (Some(msg_read), Some(msg_write)) = (
        system.message_read.as_deref().filter(|s| !s.is_empty()),
        system.message_write.as_deref().filter(|s| !s.is_empty()),
    ) && msg_read != msg_write
    {
        issues.push(
            "add_message_system suporta apenas um tipo de mensagem por sistema nesta versão."
                .to_string(),
        );
    }

    if !system.event_filters.is_empty() {
        let Some(msg_read) = system.message_read.as_deref().filter(|s| !s.is_empty()) else {
            issues.push(
                "Filtros de roteamento exigem uma 'Mensagem lida' configurada.".to_string(),
            );
            return issues;
        };
        if let Some(event_schema) = find_native_event(msg_read) {
            for filter in &system.event_filters {
                if !event_schema.supported_filters.contains(&filter.kind) {
                    issues.push(format!(
                        "Filtro '{}' não é suportado pelo evento '{}'.",
                        filter.kind.display_label(),
                        event_schema.id
                    ));
                }
            }
        }
    }

    issues
}

pub fn sync_system_registration_in_init(
    source: &str,
    system: &SystemSchemaAsset,
    catalog: &[ComponentSchemaAsset],
) -> String {
    let Some((init_start, init_end)) = find_rust_fn_span(source, "init") else {
        return source.to_string();
    };
    let fn_name = sanitize_rust_ident(&system.fn_name, "custom_system");
    let mut catalog_by_id: BTreeMap<&str, &ComponentSchemaAsset> = BTreeMap::new();
    for schema in catalog {
        catalog_by_id.insert(schema.id.as_str(), schema);
    }
    let replacement = format_system_registration_stmt(system, &catalog_by_id);
    let init_body = &source[init_start..init_end];
    let bytes = init_body.as_bytes();
    let mut cursor = 0usize;
    while let Some(rel) = init_body[cursor..].find("app.") {
        let stmt_start = cursor + rel;
        let line_start = init_body[..stmt_start]
            .rfind('\n')
            .map(|idx| idx + 1)
            .unwrap_or(0);
        let mut scan = stmt_start;
        let mut in_string = false;
        let mut stmt_end = None;
        while scan < bytes.len() {
            let b = bytes[scan];
            if in_string {
                if b == b'\\' {
                    scan += 2;
                    continue;
                }
                if b == b'"' {
                    in_string = false;
                }
                scan += 1;
                continue;
            }
            if b == b'"' {
                in_string = true;
                scan += 1;
                continue;
            }
            if b == b';' {
                stmt_end = Some(scan + 1);
                break;
            }
            scan += 1;
        }
        let Some(end_pos) = stmt_end else {
            break;
        };
        let stmt = &init_body[stmt_start..end_pos];
        let is_system_stmt = stmt.contains(".run(")
            || stmt.contains("add_system(")
            || stmt.contains("add_message_system(");
        let matches_fn = stmt.contains(&format!("({fn_name})"))
            || stmt.contains(&format!(", {fn_name})"))
            || stmt.contains(&format!(",{fn_name})"));
        if is_system_stmt && matches_fn {
            let abs_start = init_start + line_start;
            let mut abs_end = init_start + end_pos;
            if source.as_bytes().get(abs_end) == Some(&b'\n') {
                abs_end += 1;
            }
            let mut updated =
                String::with_capacity(source.len() - (abs_end - abs_start) + replacement.len());
            updated.push_str(&source[..abs_start]);
            updated.push_str(&replacement);
            updated.push_str(&source[abs_end..]);
            return updated;
        }
        cursor = end_pos;
    }
    source.to_string()
}

pub fn format_system_registration_stmt(
    system: &SystemSchemaAsset,
    catalog_by_id: &BTreeMap<&str, &ComponentSchemaAsset>,
) -> String {
    let fn_name = sanitize_rust_ident(&system.fn_name, "custom_system");
    let stage_expr = format_stage_expr(system.stage);
    let read_msg_type = system
        .message_read
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(message_rust_type);
    if let Some(msg_ty) = read_msg_type {
        let mut chain = format!("    app.on_event::<{msg_ty}>()");
        if system.stage != SystemStageSpec::PostFixed {
            chain.push_str(&format!(".in_stage({stage_expr})"));
        }
        if !system.reactive_only {
            chain.push_str(".always_run()");
        }
        for filter in &system.event_filters {
            let values: Vec<&str> = filter
                .values
                .iter()
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .collect();
            if values.is_empty() {
                continue;
            }
            match filter.kind {
                EventFilterKind::Block => {
                    if values.len() == 1 {
                        chain.push_str(&format!(".for_block(\"{}\")", values[0]));
                    } else {
                        let quoted: Vec<String> =
                            values.iter().map(|v| format!("\"{v}\"")).collect();
                        chain.push_str(&format!(".for_blocks(&[{}])", quoted.join(", ")));
                    }
                }
                EventFilterKind::BlockTag => {
                    if values.len() == 1 {
                        chain.push_str(&format!(".for_block_tag(\"{}\")", values[0]));
                    } else {
                        let quoted: Vec<String> =
                            values.iter().map(|v| format!("\"{v}\"")).collect();
                        chain.push_str(&format!(".for_block_tags(&[{}])", quoted.join(", ")));
                    }
                }
                EventFilterKind::Structure => {
                    if values.len() == 1 {
                        chain.push_str(&format!(".for_structure(\"{}\")", values[0]));
                    } else {
                        let quoted: Vec<String> =
                            values.iter().map(|v| format!("\"{v}\"")).collect();
                        chain.push_str(&format!(".for_structures(&[{}])", quoted.join(", ")));
                    }
                }
                EventFilterKind::StructureTag => {
                    if values.len() == 1 {
                        chain.push_str(&format!(".for_structure_tag(\"{}\")", values[0]));
                    } else {
                        for value in &values {
                            chain.push_str(&format!(".for_structure_tag(\"{value}\")"));
                        }
                    }
                }
                EventFilterKind::MobTag => {
                    if values.len() == 1 {
                        chain.push_str(&format!(".for_mob_tag(\"{}\")", values[0]));
                    } else {
                        for value in &values {
                            chain.push_str(&format!(".for_mob_tag(\"{value}\")"));
                        }
                    }
                }
                EventFilterKind::EntityComponent => {
                    for value in values {
                        if let Some(schema) = catalog_by_id.get(value) {
                            let struct_name = resolve_struct_name(schema);
                            chain.push_str(&format!(".for_entity_with::<{struct_name}>()"));
                        }
                    }
                }
                EventFilterKind::MobSpecies => {}
            }
        }
        chain.push_str(&format!(".run({fn_name});\n"));
        return chain;
    }
    if resolve_system_message_type(system).is_some() {
        format!("    app.add_message_system({stage_expr}, {fn_name});\n")
    } else {
        format!("    app.add_system({stage_expr}, {fn_name});\n")
    }
}

fn format_component_enum_consts(component: &ComponentSchemaAsset) -> Vec<String> {
    let struct_name = resolve_struct_name(component);
    let struct_upper = struct_name.to_uppercase();
    let mut lines = Vec::new();
    for field in &component.fields {
        if field.kind == ComponentFieldKind::Enum {
            let field_upper = sanitize_rust_ident(&field.name, "field").to_uppercase();
            for (idx, variant) in field.enum_variants.iter().enumerate() {
                let variant_upper = sanitize_rust_ident(variant, "VARIANT").to_uppercase();
                lines.push(format!(
                    "pub const {struct_upper}_{field_upper}_{variant_upper}: u32 = {idx};\n"
                ));
            }
        }
    }
    lines
}

fn format_component_struct_only(component: &ComponentSchemaAsset) -> String {
    let struct_name = resolve_struct_name(component);
    if component.is_tag || component.fields.is_empty() {
        return format!(
            "#[repr(C)]\n#[derive(Clone, Copy, Default, Pod, Zeroable, Component)]\n#[component(name = \"{}\")]\npub struct {struct_name};",
            component.id
        );
    }
    let (ordered, _, _, trailing_pad) = component.sorted_fields_and_layout();
    let mut out = format!(
        "#[repr(C)]\n#[derive(Clone, Copy, Pod, Zeroable, Component)]\n#[component(name = \"{}\")]\npub struct {struct_name} {{\n",
        component.id
    );
    for field in &ordered {
        let field_name = sanitize_rust_ident(&field.name, "field");
        out.push_str(&format!(
            "    pub {field_name}: {},\n",
            field.kind.rust_type()
        ));
    }
    if trailing_pad > 0 {
        out.push_str(&format!("    pub _pad: [u8; {trailing_pad}],\n"));
    }
    out.push('}');
    out
}

fn format_component_default_impl(component: &ComponentSchemaAsset) -> Option<String> {
    if component.is_tag || component.fields.is_empty() {
        return None;
    }
    let struct_name = resolve_struct_name(component);
    let (ordered, _, _, trailing_pad) = component.sorted_fields_and_layout();
    let mut out = format!("impl Default for {struct_name} {{\n    fn default() -> Self {{\n        Self {{\n");
    for field in &ordered {
        let field_name = sanitize_rust_ident(&field.name, "field");
        let default_expr = format_field_default_expr(field);
        out.push_str(&format!("            {field_name}: {default_expr},\n"));
    }
    if trailing_pad > 0 {
        out.push_str(&format!("            _pad: [0u8; {trailing_pad}],\n"));
    }
    out.push_str("        }\n    }\n}");
    Some(out)
}

fn write_component_definition(out: &mut String, component: &ComponentSchemaAsset) {
    for line in format_component_enum_consts(component) {
        out.push_str(&line);
    }
    out.push_str(&format_component_struct_only(component));
    out.push_str("\n\n");
    if let Some(default_impl) = format_component_default_impl(component) {
        out.push_str(&default_impl);
        out.push_str("\n\n");
    }
}

fn format_system_signature(
    system: &SystemSchemaAsset,
    catalog_by_id: &BTreeMap<&str, &ComponentSchemaAsset>,
) -> String {
    let fn_name = sanitize_rust_ident(&system.fn_name, "custom_system");
    let mut query_types: Vec<String> = Vec::new();
    let mut filter_types: Vec<String> = Vec::new();

    if system.include_entity_id {
        query_types.push("EntityId".to_string());
    }

    for col in &system.query {
        let Some(schema) = catalog_by_id.get(col.component.as_str()) else {
            continue;
        };
        let struct_name = resolve_struct_name(schema);
        match col.access {
            QueryAccessMode::Read => {
                query_types.push(format!("&'static {struct_name}"));
            }
            QueryAccessMode::Write => {
                query_types.push(format!("&'static mut {struct_name}"));
            }
            QueryAccessMode::With => {
                filter_types.push(format!("With<{struct_name}>"));
            }
            QueryAccessMode::Without => {
                filter_types.push(format!("Without<{struct_name}>"));
            }
        }
    }

    let query_tuple = format_type_tuple(&query_types);
    let query_param_type = if filter_types.is_empty() {
        format!("Query<'_, {query_tuple}>")
    } else {
        let filter_tuple = format_type_tuple(&filter_types);
        format!("Query<'_, {query_tuple}, {filter_tuple}>")
    };

    let mut out = format!("fn {fn_name}(\n");
    out.push_str(&format!("    mut query: {query_param_type},\n"));
    out.push_str("    mut commands: Commands,\n");
    if let Some(msg_ty) = resolve_system_message_type(system) {
        out.push_str(&format!("    reader: MessageReader<{msg_ty}>,\n"));
        out.push_str(&format!("    mut writer: MessageWriter<{msg_ty}>,\n"));
        out.push_str("    time: Res<Time>,\n");
    } else {
        out.push_str("    time: Res<Time>,\n");
        out.push_str("    world: Res<WorldInfo>,\n");
    }
    out.push(')');
    out
}

fn write_system_function(
    out: &mut String,
    system: &SystemSchemaAsset,
    catalog_by_id: &BTreeMap<&str, &ComponentSchemaAsset>,
) {
    let mut query_bindings: Vec<String> = Vec::new();
    let mut has_mutable_col = false;

    if system.include_entity_id {
        query_bindings.push("entity".to_string());
    }

    for (idx, col) in system.query.iter().enumerate() {
        if !catalog_by_id.contains_key(col.component.as_str()) {
            continue;
        }
        match col.access {
            QueryAccessMode::Read => {
                let binding = if col.binding.trim().is_empty() {
                    format!("col_{idx}")
                } else {
                    sanitize_rust_ident(&col.binding, "item")
                };
                query_bindings.push(binding);
            }
            QueryAccessMode::Write => {
                has_mutable_col = true;
                let binding = if col.binding.trim().is_empty() {
                    format!("col_{idx}")
                } else {
                    sanitize_rust_ident(&col.binding, "item")
                };
                query_bindings.push(binding);
            }
            QueryAccessMode::With | QueryAccessMode::Without => {}
        }
    }

    out.push_str(&format_system_signature(system, catalog_by_id));
    out.push_str(" {\n");

    if resolve_system_message_type(system).is_some() {
        out.push_str("    let _ = (&mut commands, &reader, &mut writer, &time);\n");
    } else {
        out.push_str("    let _ = (&mut commands, &time, &world);\n");
    }

    if query_bindings.is_empty() {
        out.push_str("    let _ = &mut query;\n");
    } else {
        let pattern = if query_bindings.len() == 1 {
            query_bindings[0].clone()
        } else {
            format!("({})", query_bindings.join(", "))
        };
        let iter_call = if has_mutable_col {
            "query.iter_mut()"
        } else {
            "query.iter()"
        };
        out.push_str(&format!("    for {pattern} in {iter_call} {{\n"));
        let ignore_expr = if query_bindings.len() == 1 {
            query_bindings[0].clone()
        } else {
            format!("({})", query_bindings.join(", "))
        };
        out.push_str(&format!("        let _ = {ignore_expr};\n"));
        out.push_str("    }\n");
    }
    out.push_str("}\n\n");
}

fn format_field_default_expr(field: &ComponentFieldSpec) -> String {
    match field.kind {
        ComponentFieldKind::F32 => format_f32_literal(field.default.as_f64().unwrap_or(0.0) as f32),
        ComponentFieldKind::F64 => format_f64_literal(field.default.as_f64().unwrap_or(0.0)),
        ComponentFieldKind::I32 => format!("{}i32", field.default.as_i64().unwrap_or(0) as i32),
        ComponentFieldKind::I64 => format!("{}i64", field.default.as_i64().unwrap_or(0)),
        ComponentFieldKind::I16 => format!("{}i16", field.default.as_i64().unwrap_or(0) as i16),
        ComponentFieldKind::I8 => format!("{}i8", field.default.as_i64().unwrap_or(0) as i8),
        ComponentFieldKind::U32 => format!("{}u32", field.default.as_u64().unwrap_or(0) as u32),
        ComponentFieldKind::U64 => format!("{}u64", field.default.as_u64().unwrap_or(0)),
        ComponentFieldKind::U16 => format!("{}u16", field.default.as_u64().unwrap_or(0) as u16),
        ComponentFieldKind::U8 => format!("{}u8", field.default.as_u64().unwrap_or(0) as u8),
        ComponentFieldKind::Bool => {
            let is_true = field
                .default
                .as_bool()
                .unwrap_or_else(|| field.default.as_u64().is_some_and(|n| n != 0));
            if is_true {
                "VoxBool::TRUE".to_string()
            } else {
                "VoxBool::FALSE".to_string()
            }
        }
        ComponentFieldKind::Vec2F32 => format_float_array_literal(&field.default, 2),
        ComponentFieldKind::Vec3F32 | ComponentFieldKind::ColorRgb => {
            format_float_array_literal(&field.default, 3)
        }
        ComponentFieldKind::Vec4F32 => format_float_array_literal(&field.default, 4),
        ComponentFieldKind::Vec3I32 => {
            let arr = field.default.as_array();
            let mut vals = [0i32; 3];
            if let Some(items) = arr {
                for idx in 0..3 {
                    vals[idx] = items.get(idx).and_then(Value::as_i64).unwrap_or(0) as i32;
                }
            }
            format!("[{}i32, {}i32, {}i32]", vals[0], vals[1], vals[2])
        }
        ComponentFieldKind::BlockRef
        | ComponentFieldKind::StructureRef
        | ComponentFieldKind::MobSpeciesRef => "0u32".to_string(),
        ComponentFieldKind::BlockTagRef
        | ComponentFieldKind::MobTagRef
        | ComponentFieldKind::StructureTagRef => {
            let hash = field
                .default
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| fnv1a_64_str(s))
                .unwrap_or_else(|| field.default.as_u64().unwrap_or(0));
            format!("{hash:#x}u64")
        }
        ComponentFieldKind::Enum => {
            if let Some(variant) = field.default.as_str()
                && let Some(idx) = field.enum_variants.iter().position(|item| item == variant)
            {
                format!("{idx}u32")
            } else {
                format!("{}u32", field.default.as_u64().unwrap_or(0) as u32)
            }
        }
    }
}

fn format_float_array_literal(value: &Value, len: usize) -> String {
    let arr = value.as_array();
    let mut parts = Vec::with_capacity(len);
    for idx in 0..len {
        let number = arr
            .and_then(|items| items.get(idx))
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32;
        parts.push(format_f32_literal(number));
    }
    format!("[{}]", parts.join(", "))
}

fn format_f32_literal(value: f32) -> String {
    let safe = if value.is_finite() { value } else { 0.0 };
    let text = format!("{safe}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        format!("{text}f32")
    } else {
        format!("{text}.0f32")
    }
}

fn format_f64_literal(value: f64) -> String {
    let safe = if value.is_finite() { value } else { 0.0 };
    let text = format!("{safe}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        format!("{text}f64")
    } else {
        format!("{text}.0f64")
    }
}

fn format_stage_expr(stage: SystemStageSpec) -> String {
    match stage {
        SystemStageSpec::FixedEveryTick => "Stage::FixedEveryTick".to_string(),
        SystemStageSpec::FixedFast => "Stage::FixedFast".to_string(),
        SystemStageSpec::FixedMedium => "Stage::FixedMedium".to_string(),
        SystemStageSpec::FixedSlow => "Stage::FixedSlow".to_string(),
        SystemStageSpec::FixedVerySlow => "Stage::FixedVerySlow".to_string(),
        SystemStageSpec::FixedCustomInterval { period, phase } => {
            format!(
                "Stage::FixedCustomInterval {{ period: {}, phase: {} }}",
                period.max(1),
                phase
            )
        }
        SystemStageSpec::PostFixed => "Stage::PostFixed".to_string(),
    }
}

fn format_type_tuple(types: &[String]) -> String {
    match types.len() {
        0 => "()".to_string(),
        1 => types[0].clone(),
        _ => format!("({})", types.join(", ")),
    }
}

fn resolve_system_message_type(system: &SystemSchemaAsset) -> Option<&'static str> {
    system
        .message_read
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(message_rust_type)
        .or_else(|| {
            system
                .message_write
                .as_deref()
                .filter(|s| !s.is_empty())
                .and_then(message_rust_type)
        })
}

fn message_rust_type(message_id: &str) -> Option<&'static str> {
    BUILTIN_ECS_MESSAGES
        .iter()
        .find(|(id, _)| *id == message_id)
        .map(|(_, rust_ty)| *rust_ty)
}

fn resolve_struct_name(component: &ComponentSchemaAsset) -> String {
    if component.struct_name.trim().is_empty() {
        "CustomComponent".to_string()
    } else {
        sanitize_rust_ident(component.struct_name.trim(), "CustomComponent")
    }
}

fn sanitize_rust_ident(raw: &str, fallback: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        fallback.to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ecs_model::{QueryColumnSpec, native_component_catalog};
    use crate::wasm_compiler::{compile_unified_mod_ecs_to_wasm, inspect_wasm_exports};

    #[test]
    fn codegen_orders_pod_fields_adds_explicit_padding_and_enum_constants() {
        let mut comp = ComponentSchemaAsset::default_new("demo", "mixed_state");
        comp.struct_name = "MixedState".to_string();
        comp.fields = vec![
            ComponentFieldSpec::default_new("flag".to_string(), ComponentFieldKind::Bool),
            ComponentFieldSpec::default_new("small".to_string(), ComponentFieldKind::U8),
            ComponentFieldSpec::default_new("heat".to_string(), ComponentFieldKind::F32),
            ComponentFieldSpec::default_new("mask".to_string(), ComponentFieldKind::U64),
            ComponentFieldSpec::default_new("offset".to_string(), ComponentFieldKind::Vec3F32),
            ComponentFieldSpec {
                name: "mode".to_string(),
                kind: ComponentFieldKind::Enum,
                default: json!("active"),
                min: None,
                max: None,
                step: None,
                enum_variants: vec!["idle".to_string(), "active".to_string()],
                tooltip: None,
            },
        ];

        let generator = RustEcsGenerator;
        let code = generator
            .generate_mod_source("demo", &[comp], &[], &native_component_catalog())
            .expect("codegen deve suceder");

        assert!(code.contains("pub const MIXEDSTATE_MODE_IDLE: u32 = 0;"));
        assert!(code.contains("pub const MIXEDSTATE_MODE_ACTIVE: u32 = 1;"));
        assert!(code.contains("pub flag: VoxBool,"));
        assert!(code.contains("pub _pad: [u8; 2],"));
        assert!(code.contains("impl Default for MixedState"));
        assert!(code.contains("mode: 1u32,"));
        assert!(code.contains("export_mod!(init);"));
    }

    #[test]
    fn codegen_validates_aliasing_and_query_column_limit() {
        let comp = ComponentSchemaAsset::default_new("demo", "health");
        let catalog = vec![comp.clone()];

        let mut aliasing_sys = SystemSchemaAsset::default_new("demo", "bad");
        aliasing_sys.query = vec![
            QueryColumnSpec {
                component: comp.id.clone(),
                access: QueryAccessMode::Write,
                binding: "w".to_string(),
            },
            QueryColumnSpec {
                component: comp.id.clone(),
                access: QueryAccessMode::Read,
                binding: "r".to_string(),
            },
        ];
        let aliasing_issues = validate_system_query(&aliasing_sys, &catalog);
        assert!(!aliasing_issues.is_empty());

        let mut too_many = SystemSchemaAsset::default_new("demo", "wide");
        too_many.query = (0..17)
            .map(|_| QueryColumnSpec {
                component: comp.id.clone(),
                access: QueryAccessMode::Read,
                binding: String::new(),
            })
            .collect();
        let limit_issues = validate_system_query(&too_many, &catalog);
        assert!(limit_issues.iter().any(|msg| msg.contains("16")));
    }

    #[test]
    fn manual_edit_detection_uses_fnv1a_hash() {
        let generated = "fn init(app: &mut App) {}\n";
        let hash = fnv1a_64_str(generated);
        assert!(!is_source_manually_edited("", Some(hash), generated));
        assert!(!is_source_manually_edited(generated, Some(hash), generated));
        assert!(is_source_manually_edited(
            "fn init(app: &mut App) { let _ = app; }\n",
            Some(hash),
            generated
        ));
    }

    #[test]
    fn generated_mod_with_filters_and_messages_compiles_to_wasm32() {
        let mut comp = ComponentSchemaAsset::default_new("demo", "burn_state");
        comp.struct_name = "BurnState".to_string();
        comp.fields = vec![
            ComponentFieldSpec::default_new("fuel".to_string(), ComponentFieldKind::F32),
            ComponentFieldSpec::default_new("lit".to_string(), ComponentFieldKind::Bool),
            ComponentFieldSpec::default_new("flags".to_string(), ComponentFieldKind::U8),
            ComponentFieldSpec::default_new("tag_hash".to_string(), ComponentFieldKind::U64),
        ];

        let mut tick_sys = SystemSchemaAsset::default_new("demo", "burn_tick");
        tick_sys.include_entity_id = true;
        tick_sys.stage = SystemStageSpec::FixedCustomInterval {
            period: 15,
            phase: 2,
        };
        tick_sys.query = vec![
            QueryColumnSpec {
                component: comp.id.clone(),
                access: QueryAccessMode::Write,
                binding: "burn".to_string(),
            },
            QueryColumnSpec {
                component: "vox:dynamic_voxel_light".to_string(),
                access: QueryAccessMode::With,
                binding: String::new(),
            },
        ];

        let mut msg_sys = SystemSchemaAsset::default_new("demo", "on_break");
        msg_sys.message_read = Some("vox:block_broken".to_string());
        msg_sys.query = vec![QueryColumnSpec {
            component: comp.id.clone(),
            access: QueryAccessMode::Read,
            binding: "burn".to_string(),
        }];

        let code = RustEcsGenerator
            .generate_mod_source(
                "demo",
                &[comp],
                &[tick_sys, msg_sys],
                &native_component_catalog(),
            )
            .expect("codegen deve suceder");

        let work_root = std::env::temp_dir().join(format!(
            "vox_ecs_codegen_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&work_root);
        let result = compile_unified_mod_ecs_to_wasm(&work_root, "demo", &code);
        assert!(result.success, "falha build wasm32: {}", result.log);

        let wasm_bytes = result.wasm_bytes.expect("bytes wasm");
        let summary = inspect_wasm_exports(&wasm_bytes).expect("exports validos");
        assert!(summary.has_memory);
        assert!(summary.has_mod_init);
        assert!(summary.has_run_system);

        let reflected = vox_vpack::wasm_reflect::parse_wasm_reflection(&wasm_bytes);
        assert!(reflected.iter().any(|s| s.name == "demo:burn_state"));
        let _ = std::fs::remove_dir_all(&work_root);
    }

    #[test]
    fn find_rust_fn_span_extracts_and_replaces_exact_function() {
        let source_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/ecs/core.rs");
        let source = std::fs::read_to_string(source_path).expect("mods/core/ecs/core.rs");

        for fn_name in [
            "torch_fuel_tick_system",
            "cacto_structure_break_system",
            "cacto_block_break_system",
        ] {
            let (start, end) = find_rust_fn_span(&source, fn_name).expect("funcao encontrada");
            let slice = &source[start..end];
            assert!(slice.starts_with(&format!("fn {fn_name}(")));
            assert!(slice.ends_with('}'));
        }

        let synthetic = "fn alpha() {\n    let s = \"}\";\n    let _ = s;\n}\n\nfn beta() {\n    let _ = 1;\n}\n";
        let (start, end) = find_rust_fn_span(synthetic, "alpha").expect("alpha");
        let replaced = format!("{}fn alpha() {{\n    let _ = 2;\n}}{}", &synthetic[..start], &synthetic[end..]);
        assert!(replaced.contains("fn alpha() {\n    let _ = 2;\n}"));
        assert!(replaced.contains("fn beta() {\n    let _ = 1;\n}"));
    }

    #[test]
    fn regenerate_single_system_preserves_other_systems_and_helpers() {
        let source_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core/ecs/core.rs");
        let original = std::fs::read_to_string(source_path).expect("mods/core/ecs/core.rs");
        let (ts, te) =
            find_rust_fn_span(&original, "torch_fuel_tick_system").expect("torch span");
        let original_torch = original[ts..te].to_string();
        let (hs, he) =
            find_rust_fn_span(&original, "compute_fuel_light_scale").expect("helper span");
        let original_helper = original[hs..he].to_string();

        let mut cacto_sys = SystemSchemaAsset::default_new("core", "cacto_block_break");
        cacto_sys.fn_name = "cacto_block_break_system".to_string();
        cacto_sys.message_read = Some("vox:block_broken".to_string());

        let (updated, gen_fn) = regenerate_single_system_in_source(
            &original,
            "core",
            &cacto_sys,
            &[],
            &[cacto_sys.clone()],
            &native_component_catalog(),
        )
        .expect("regenerar apenas um sistema");

        assert!(gen_fn.starts_with("fn cacto_block_break_system("));
        let (uts, ute) =
            find_rust_fn_span(&updated, "torch_fuel_tick_system").expect("torch atualizado");
        assert_eq!(&updated[uts..ute], original_torch.as_str());
        let (uhs, uhe) =
            find_rust_fn_span(&updated, "compute_fuel_light_scale").expect("helper atualizado");
        assert_eq!(&updated[uhs..uhe], original_helper.as_str());
    }

    #[test]
    fn reload_single_system_from_disk_only_updates_selected_function() {
        let disk = "fn torch_fuel_tick_system() {\n    let _ = 1;\n}\n\nfn cacto_block_break_system() {\n    let _ = 99;\n}\n";
        let memory = "fn torch_fuel_tick_system() {\n    let _ = 42;\n}\n\nfn cacto_block_break_system() {\n    let _ = 0;\n}\n";

        let reloaded = reload_single_system_from_disk_source(
            memory,
            disk,
            "cacto_block_break_system",
        )
        .expect("recarregar sistema");
        assert!(reloaded.contains("let _ = 42;"));
        assert!(reloaded.contains("let _ = 99;"));
    }

    #[test]
    fn regenerate_single_system_updates_signature_and_preserves_user_body() {
        let original = r#"use vox_mod_sdk::{App, Commands, Component, MessageReader, MessageWriter, Pod, Query, Res, Stage, Time, Zeroable, voxel, BlockBrokenMessage, INVALID_BLOCK_ID};

const USER_CONST: i32 = 42;

fn cacto_block_break_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<BlockBrokenMessage>,
    mut writer: MessageWriter<BlockBrokenMessage>,
    time: Res<Time>,
) {
    let _ = (&mut query, &mut writer, &time, USER_CONST, INVALID_BLOCK_ID);
    let _ = voxel::get_block(0, 0, 0);
}

fn init(app: &mut App) {
    app.register_message::<BlockBrokenMessage>();
    app.on_event::<BlockBrokenMessage>().for_block("core:grama").run(cacto_block_break_system);
    log::info("core: modulo ECS inicializado");
}

export_mod!(init);
"#;

        let mut sys = SystemSchemaAsset::default_new("core", "cacto_block_break");
        sys.fn_name = "cacto_block_break_system".to_string();
        sys.stage = SystemStageSpec::PostFixed;
        sys.message_read = Some("vox:block_broken".to_string());
        sys.query = vec![QueryColumnSpec {
            component: "vox:voxel_position".to_string(),
            access: QueryAccessMode::Read,
            binding: "position".to_string(),
        }];
        sys.event_filters = vec![crate::ecs_model::EventFilterSpec {
            kind: EventFilterKind::Block,
            values: vec!["core:cactus_bottom".to_string()],
        }];

        let (updated, updated_fn) = regenerate_single_system_in_source(
            original,
            "core",
            &sys,
            &[],
            &[sys.clone()],
            &native_component_catalog(),
        )
        .expect("regenerar sistema preservando corpo");

        assert!(updated_fn.contains("&'static VoxelPosition"));
        assert!(updated_fn.contains("voxel::get_block(0, 0, 0)"));
        assert!(updated.contains("USER_CONST"));
        assert!(updated.contains("INVALID_BLOCK_ID"));
        assert!(updated.contains("VoxelPosition"));
        assert!(updated.contains(".for_block(\"core:cactus_bottom\").run(cacto_block_break_system);"));
        assert!(updated.contains("app.register_component::<VoxelPosition>();"));
    }

    #[test]
    fn regenerate_full_mod_preserves_bodies_helpers_constants_and_updates_boilerplate() {
        let original = r#"use vox_mod_sdk::{App, Commands, Component, Pod, Query, Res, Stage, Time, WorldInfo, Zeroable, export_mod, log, voxel};

const MY_CUSTOM_CONST: f32 = 9.5;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Component)]
#[component(name = "core:torch_fuel")]
pub struct TorchFuel {
    pub remaining: f32,
}

impl Default for TorchFuel {
    fn default() -> Self {
        Self { remaining: 10.0f32 }
    }
}

fn torch_fuel_tick_system(
    mut query: Query<'_, &'static mut TorchFuel>,
    mut commands: Commands,
    time: Res<Time>,
    world: Res<WorldInfo>,
) {
    let _ = (&mut commands, &time, &world);
    let _ = my_helper(MY_CUSTOM_CONST);
}

fn my_helper(value: f32) -> f32 {
    value * 2.0
}

fn init(app: &mut App) {
    app.register_component::<TorchFuel>();
    app.add_system(Stage::FixedSlow, torch_fuel_tick_system);
    log::info("core: modulo ECS inicializado");
}

export_mod!(init);
"#;

        let mut comp = ComponentSchemaAsset::default_new("core", "torch_fuel");
        comp.struct_name = "TorchFuel".to_string();
        comp.fields = vec![
            ComponentFieldSpec::default_new("remaining".to_string(), ComponentFieldKind::F32),
            ComponentFieldSpec::default_new("capacity".to_string(), ComponentFieldKind::F32),
        ];

        let mut existing_sys = SystemSchemaAsset::default_new("core", "torch_fuel_tick");
        existing_sys.fn_name = "torch_fuel_tick_system".to_string();
        existing_sys.stage = SystemStageSpec::FixedSlow;
        existing_sys.include_entity_id = true;
        existing_sys.query = vec![QueryColumnSpec {
            component: comp.id.clone(),
            access: QueryAccessMode::Write,
            binding: "fuel".to_string(),
        }];

        let mut new_sys = SystemSchemaAsset::default_new("core", "on_break");
        new_sys.fn_name = "on_break_system".to_string();
        new_sys.stage = SystemStageSpec::PostFixed;
        new_sys.message_read = Some("vox:block_broken".to_string());

        let updated = regenerate_mod_source_preserving_user_code(
            original,
            "core",
            &[comp],
            &[existing_sys, new_sys],
            &native_component_catalog(),
        )
        .expect("regenerar modulo completo preservando codigo");

        assert!(updated.contains("const MY_CUSTOM_CONST: f32 = 9.5;"));
        assert!(updated.contains("fn my_helper(value: f32) -> f32"));
        assert!(updated.contains("let _ = my_helper(MY_CUSTOM_CONST);"));
        assert!(updated.contains("voxel"));
        assert!(updated.contains("pub capacity: f32,"));
        assert!(updated.contains("EntityId, &'static mut TorchFuel"));
        assert!(updated.contains("fn on_break_system("));
        assert!(updated.contains("app.on_event::<BlockBrokenMessage>().run(on_break_system);"));
    }

    #[test]
    fn regenerate_adds_new_component_flight_ai_in_both_single_and_full_modes() {
        let original = r#"use vox_mod_sdk::{App, Commands, Component, Pod, Query, Res, Stage, Time, WorldInfo, Zeroable, export_mod, log};

fn tick_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    time: Res<Time>,
    world: Res<WorldInfo>,
) {
    let _ = (&mut query, &mut commands, &time, &world);
}

fn init(app: &mut App) {
    app.add_system(Stage::FixedSlow, tick_system);
    log::info("core: modulo ECS inicializado");
}

export_mod!(init);
"#;

        let mut flight = ComponentSchemaAsset::default_new("core", "bat_flight_ai");
        flight.struct_name = "FlightAi".to_string();
        flight.fields = vec![
            ComponentFieldSpec::default_new("target_altitude".to_string(), ComponentFieldKind::F32),
            ComponentFieldSpec::default_new("mode".to_string(), ComponentFieldKind::I32),
        ];
        let mut sys = SystemSchemaAsset::default_new("core", "tick");
        sys.fn_name = "tick_system".to_string();

        let (single_updated, _) = regenerate_single_system_in_source(
            original,
            "core",
            &sys,
            &[flight.clone()],
            &[sys.clone()],
            &native_component_catalog(),
        )
        .expect("single mode sync component");
        assert!(single_updated.contains("pub struct FlightAi {"));
        assert!(single_updated.contains("impl Default for FlightAi"));
        assert!(single_updated.contains("app.register_component::<FlightAi>();"));

        let full_updated = regenerate_mod_source_preserving_user_code(
            original,
            "core",
            &[flight],
            &[sys],
            &native_component_catalog(),
        )
        .expect("full mode sync component");
        assert!(full_updated.contains("pub struct FlightAi {"));
        assert!(full_updated.contains("impl Default for FlightAi"));
        assert!(full_updated.contains("app.register_component::<FlightAi>();"));
    }

    #[test]
    fn codegen_supports_new_events_mob_tag_and_edit_guards() {
        let mut sys = SystemSchemaAsset::default_new("core", "on_mob_tick");
        sys.message_read = Some("vox:random_mob_tick".to_string());
        sys.event_filters.push(crate::ecs_model::EventFilterSpec {
            kind: EventFilterKind::MobTag,
            values: vec!["herbivore".to_string()],
        });
        let source = RustEcsGenerator
            .generate_mod_source("core", &[], &[sys], &native_component_catalog())
            .expect("generate mod source");
        assert!(source.contains("RandomMobTickMessage"));
        assert!(source.contains(".for_mob_tag(\"herbivore\")"));

        let guard = generate_edit_guard_snippet("before_block_place", "guard_sapling");
        assert!(guard.contains("on_before_block_place().run(guard_sapling)"));
        assert!(guard.contains("BeforeBlockPlaceEvent"));
    }
}
