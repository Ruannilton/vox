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

pub(crate) fn builtin_message_rust_types() -> impl Iterator<Item = &'static str> {
    BUILTIN_ECS_MESSAGES.iter().map(|(_, rust_name)| *rust_name)
}

pub fn builtin_ecs_message_options() -> Vec<(String, String)> {
    BUILTIN_ECS_MESSAGES
        .iter()
        .map(|(id, rust_name)| (id.to_string(), format!("{id} ({rust_name})")))
        .collect()
}

pub(crate) fn generate_single_system_function(
    system: &SystemSchemaAsset,
    catalog: &[ComponentSchemaAsset],
) -> Result<String, String> {
    let issues = validate_system_query(system, catalog);
    if !issues.is_empty() {
        return Err(format!("Sistema '{}': {}", system.id, issues.join("\n")));
    }
    let mut out = String::new();
    write_system_function(&mut out, system, catalog);
    Ok(out.trim_end().to_string())
}

pub(crate) fn generate_component_definition(component: &ComponentSchemaAsset) -> String {
    let mut definition = String::new();
    write_component_definition(&mut definition, component);
    definition.trim_end().to_string()
}

pub(crate) fn component_enum_constant_names(component: &ComponentSchemaAsset) -> Vec<String> {
    format_component_enum_consts(component)
        .iter()
        .filter_map(|line| line.strip_prefix("pub const ")?.split(':').next())
        .map(str::to_string)
        .collect()
}

pub(crate) fn replace_system_signature(
    source: &str,
    system: &SystemSchemaAsset,
    catalog: &[ComponentSchemaAsset],
) -> Result<Option<String>, String> {
    let issues = validate_system_query(system, catalog);
    if !issues.is_empty() {
        return Err(format!("Sistema '{}': {}", system.id, issues.join("\n")));
    }
    let function_name = sanitize_rust_ident(&system.fn_name, "custom_system");
    let Some((start, body_start, _)) = find_rust_fn_parts(source, &function_name) else {
        return Ok(None);
    };
    let signature = format!("{} ", format_system_signature(system, catalog));
    Ok(Some(replace_span(source, start, body_start, &signature)))
}

pub(crate) fn sync_components_in_source(source: &str, components: &[ComponentSchemaAsset]) -> String {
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

fn fnv1a_64_str(source: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in source.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3u64);
    }
    hash
}

fn find_rust_fn_parts(source: &str, fn_name: &str) -> Option<(usize, usize, usize)> {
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

pub(crate) fn merge_vox_mod_sdk_imports(source: &str, required: &BTreeSet<String>) -> String {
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

pub(crate) fn collect_mod_requirements(
    components: &[ComponentSchemaAsset],
    systems: &[SystemSchemaAsset],
    native_catalog: &[ComponentSchemaAsset],
) -> Result<
    (
        Vec<ComponentSchemaAsset>,
        BTreeSet<String>,
        BTreeSet<String>,
    ),
    String,
> {
    let mut catalog: Vec<ComponentSchemaAsset> = Vec::new();
    catalog.extend(native_catalog.iter().cloned());
    catalog.extend(components.iter().cloned());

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

    let mut registered_components: BTreeSet<String> =
        components.iter().map(resolve_struct_name).collect();
    let mut registered_messages: BTreeSet<String> = BTreeSet::new();
    for system in systems {
        if let Some(message_type) = resolve_system_message_type(system) {
            registered_messages.insert(message_type.to_string());
        }
        for column in &system.query {
            if let Some(schema) = catalog
                .iter()
                .find(|schema| schema.id == column.component)
            {
                registered_components.insert(resolve_struct_name(schema));
            }
        }
    }

    Ok((catalog, registered_components, registered_messages))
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

pub(crate) fn format_system_registration_stmt(
    system: &SystemSchemaAsset,
    catalog_by_id: &BTreeMap<&str, &ComponentSchemaAsset>,
    callable: &str,
) -> String {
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
        chain.push_str(&format!(".run({callable});\n"));
        return chain;
    }
    if resolve_system_message_type(system).is_some() {
        format!("    app.add_message_system({stage_expr}, {callable});\n")
    } else {
        format!("    app.add_system({stage_expr}, {callable});\n")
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

pub(crate) fn format_system_signature(
    system: &SystemSchemaAsset,
    catalog: &[ComponentSchemaAsset],
) -> String {
    let catalog_by_id: BTreeMap<&str, &ComponentSchemaAsset> = catalog
        .iter()
        .map(|schema| (schema.id.as_str(), schema))
        .collect();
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

    let mut out = format!("pub(crate) fn {fn_name}(\n");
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
    catalog: &[ComponentSchemaAsset],
) {
    let mut query_bindings: Vec<String> = Vec::new();
    let mut has_mutable_col = false;

    if system.include_entity_id {
        query_bindings.push("entity".to_string());
    }

    for (idx, col) in system.query.iter().enumerate() {
        if !catalog.iter().any(|schema| schema.id == col.component) {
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

    out.push_str(&format_system_signature(system, catalog));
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

pub(crate) fn resolve_struct_name(component: &ComponentSchemaAsset) -> String {
    if component.struct_name.trim().is_empty() {
        "CustomComponent".to_string()
    } else {
        sanitize_rust_ident(component.struct_name.trim(), "CustomComponent")
    }
}

pub(crate) fn sanitize_rust_ident(raw: &str, fallback: &str) -> String {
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
    use crate::ecs_model::QueryColumnSpec;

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

        let code = generate_component_definition(&comp);

        assert!(code.contains("pub const MIXEDSTATE_MODE_IDLE: u32 = 0;"));
        assert!(code.contains("pub const MIXEDSTATE_MODE_ACTIVE: u32 = 1;"));
        assert!(code.contains("pub flag: VoxBool,"));
        assert!(code.contains("pub _pad: [u8; 2],"));
        assert!(code.contains("impl Default for MixedState"));
        assert!(code.contains("mode: 1u32,"));
        assert_eq!(
            component_enum_constant_names(&comp),
            ["MIXEDSTATE_MODE_IDLE", "MIXEDSTATE_MODE_ACTIVE"]
        );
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
    fn codegen_supports_new_events_mob_tag_and_edit_guards() {
        let mut sys = SystemSchemaAsset::default_new("core", "on_mob_tick");
        sys.message_read = Some("vox:random_mob_tick".to_string());
        sys.event_filters.push(crate::ecs_model::EventFilterSpec {
            kind: EventFilterKind::MobTag,
            values: vec!["herbivore".to_string()],
        });
        let registration = format_system_registration_stmt(
            &sys,
            &BTreeMap::new(),
            "systems::on_mob_tick::on_mob_tick_system",
        );
        assert!(registration.contains("on_event::<RandomMobTickMessage>()"));
        assert!(registration.contains(".for_mob_tag(\"herbivore\")"));
        assert!(registration.contains(".run(systems::on_mob_tick::on_mob_tick_system);"));

        let guard = generate_edit_guard_snippet("before_block_place", "guard_sapling");
        assert!(guard.contains("on_before_block_place().run(guard_sapling)"));
        assert!(guard.contains("BeforeBlockPlaceEvent"));
    }
}
