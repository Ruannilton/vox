use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use proc_macro2::{TokenStream, TokenTree};
use quote::ToTokens;
use syn::spanned::Spanned;

use crate::ecs_codegen::{
    builtin_message_rust_types, collect_mod_requirements, component_enum_constant_names,
    format_system_registration_stmt, format_system_signature, generate_component_definition,
    generate_single_system_function, merge_vox_mod_sdk_imports, replace_system_signature,
    resolve_struct_name, sanitize_rust_ident, sync_components_in_source,
};
use crate::ecs_model::{
    ComponentFieldKind, ComponentSchemaAsset, SystemSchemaAsset, sanitize_component_stem,
};

pub(crate) const COMPONENTS_DIRECTORY: &str = "components";
pub(crate) const SYSTEMS_DIRECTORY: &str = "systems";
pub(crate) const SHARED_DIRECTORY: &str = "shared";
pub(crate) const COMMON_MODULE_NAME: &str = "shared/common";

const MODULE_DIRECTORIES: [&str; 3] = [COMPONENTS_DIRECTORY, SHARED_DIRECTORY, SYSTEMS_DIRECTORY];
const SDK_CRATE: &str = "vox_mod_sdk";
const SYSTEM_SDK_NAMES: &[&str] = &[
    "Commands",
    "EntityId",
    "MessageReader",
    "MessageWriter",
    "Query",
    "Res",
    "Time",
    "With",
    "Without",
    "WorldInfo",
];
const ROOT_SDK_NAMES: &[&str] = &["App", "Stage", "export_mod", "log"];
const INITIALIZED_LOG_MARKER: &str = "modulo ECS inicializado";

pub(crate) type EcsSourceFiles = BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EcsSourceKind {
    ModuleRoot,
    Component,
    System,
    Shared,
    Standalone,
}

pub(crate) struct EcsSourceContext<'a> {
    pub(crate) mod_id: &'a str,
    pub(crate) components: &'a [ComponentSchemaAsset],
    pub(crate) systems: &'a [SystemSchemaAsset],
    pub(crate) native_catalog: &'a [ComponentSchemaAsset],
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ImportedName {
    prefix: String,
    leaf: String,
    alias: Option<String>,
}

struct ParsedItem {
    item: syn::Item,
    text: String,
    source_start: usize,
    comment_length: usize,
    identifiers: BTreeSet<String>,
}

struct ParsedStatement {
    statement: syn::Stmt,
    text: String,
}

struct ParsedSource {
    inner_attributes: String,
    imports: Vec<ImportedName>,
    items: Vec<ParsedItem>,
    init_statements: Vec<ParsedStatement>,
    trailing_comments: String,
}

enum GeneratedCall {
    RegisterType(String),
    RunSystem(syn::Path),
}

struct RootParts {
    inner_attributes: String,
    imports: Vec<ImportedName>,
    optional_imports: Vec<ImportedName>,
    items: Vec<String>,
    statements: Vec<String>,
}

impl ImportedName {
    fn new(prefix: &str, leaf: &str) -> Self {
        Self {
            prefix: prefix.to_string(),
            leaf: leaf.to_string(),
            alias: None,
        }
    }

    fn visible_name(&self) -> &str {
        if let Some(alias) = &self.alias {
            return alias;
        }
        if self.leaf == "self" {
            return self.prefix.rsplit("::").next().unwrap_or(&self.prefix);
        }
        &self.leaf
    }

    fn rendered_leaf(&self) -> String {
        match &self.alias {
            Some(alias) => format!("{} as {alias}", self.leaf),
            None => self.leaf.clone(),
        }
    }
}

impl EcsSourceKind {
    pub(crate) fn of(name: &str, mod_id: &str) -> Self {
        match name.split_once('/') {
            Some((COMPONENTS_DIRECTORY, _)) => Self::Component,
            Some((SYSTEMS_DIRECTORY, _)) => Self::System,
            Some((SHARED_DIRECTORY, _)) => Self::Shared,
            None if name == mod_id => Self::ModuleRoot,
            _ => Self::Standalone,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::ModuleRoot => "Raiz",
            Self::Component => "Componente",
            Self::System => "Sistema",
            Self::Shared => "Compartilhado",
            Self::Standalone => "Avulso",
        }
    }
}

pub(crate) fn module_identifier(stem: &str) -> String {
    let clean = sanitize_component_stem(stem);
    if clean.starts_with(|first: char| first.is_ascii_digit()) {
        return format!("m_{clean}");
    }
    if syn::parse_str::<syn::Ident>(&clean).is_err() {
        return format!("{clean}_");
    }
    clean
}

pub(crate) fn component_module_name(component: &ComponentSchemaAsset) -> String {
    format!(
        "{COMPONENTS_DIRECTORY}/{}",
        module_identifier(&component.stem())
    )
}

pub(crate) fn system_module_name(system: &SystemSchemaAsset) -> String {
    format!("{SYSTEMS_DIRECTORY}/{}", module_identifier(&system.stem()))
}

pub(crate) fn module_path(name: &str) -> String {
    format!("crate::{}", name.replace('/', "::"))
}

pub(crate) fn shared_module_template(name: &str) -> String {
    let stem = name.rsplit('/').next().unwrap_or(name);
    format!("pub(crate) fn {stem}_exemplo() {{}}\n")
}

pub(crate) fn is_unified_source(files: &EcsSourceFiles, context: &EcsSourceContext<'_>) -> bool {
    let Some(root) = files.get(context.mod_id) else {
        return false;
    };
    let Ok(parsed) = syn::parse_file(root) else {
        return false;
    };
    parsed.items.iter().any(|item| match item {
        syn::Item::Fn(function) => {
            let function_name = function.sig.ident.to_string();
            context
                .systems
                .iter()
                .any(|system| sanitize_rust_ident(&system.fn_name, "") == function_name)
        }
        syn::Item::Struct(structure) => {
            let struct_name = structure.ident.to_string();
            context
                .components
                .iter()
                .any(|component| resolve_struct_name(component) == struct_name)
        }
        _ => false,
    })
}

pub(crate) fn split_unified_source(
    files: &EcsSourceFiles,
    context: &EcsSourceContext<'_>,
) -> Result<EcsSourceFiles, String> {
    let source = files
        .get(context.mod_id)
        .ok_or_else(|| format!("ecs/{}.rs não existe.", context.mod_id))?;
    let parsed = parse_source(source)?;
    for entry in &parsed.items {
        if !is_movable_item(&entry.item) {
            return Err(format!(
                "ecs/{}.rs tem um item que o Studio não sabe mover: {}",
                context.mod_id,
                first_code_line(&entry.text)
            ));
        }
    }

    let homes = assign_item_homes(&parsed, context);
    let mut defined_in: BTreeMap<String, String> = BTreeMap::new();
    for (entry, home) in parsed.items.iter().zip(&homes) {
        if let Some(name) = defined_name(&entry.item) {
            defined_in.insert(name, home.clone());
        }
    }

    let used_anywhere: BTreeSet<String> = parsed
        .items
        .iter()
        .flat_map(|entry| entry.identifiers.iter().cloned())
        .chain(
            parsed
                .init_statements
                .iter()
                .flat_map(|entry| identifiers_of(&entry.statement)),
        )
        .collect();

    let mut bodies: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut identifiers_by_file: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (entry, home) in parsed.items.iter().zip(&homes) {
        bodies
            .entry(home.clone())
            .or_default()
            .push(text_visible_in_crate(entry));
        identifiers_by_file
            .entry(home.clone())
            .or_default()
            .extend(entry.identifiers.iter().cloned());
    }
    if !parsed.trailing_comments.is_empty() {
        bodies
            .entry(COMMON_MODULE_NAME.to_string())
            .or_default()
            .push(parsed.trailing_comments.clone());
    }

    if let Some(existing) = bodies.keys().find(|name| files.contains_key(*name)) {
        return Err(format!(
            "ecs/{existing}.rs já existe; junte o código à mão ou renomeie esse arquivo."
        ));
    }

    let mut result = files.clone();
    for (name, texts) in &bodies {
        let used = identifiers_by_file.get(name).cloned().unwrap_or_default();
        let mut imports: BTreeSet<ImportedName> = parsed
            .imports
            .iter()
            .filter(|import| {
                import.leaf == "*"
                    || used.contains(import.visible_name())
                    || !used_anywhere.contains(import.visible_name()) && import.prefix != SDK_CRATE
            })
            .cloned()
            .collect();
        for (definition, home) in &defined_in {
            if home != name && used.contains(definition) {
                imports.insert(ImportedName::new(&module_path(home), definition));
            }
        }
        result.insert(name.clone(), join_source(&imports, texts));
    }

    let mut optional_imports = parsed.imports.clone();
    optional_imports.extend(
        defined_in
            .iter()
            .map(|(definition, home)| ImportedName::new(&module_path(home), definition)),
    );
    let system_functions: BTreeSet<String> = context
        .systems
        .iter()
        .map(|system| sanitize_rust_ident(&system.fn_name, "custom_system"))
        .collect();
    let statements = keep_author_statements(
        parsed.init_statements,
        &parsed.imports,
        &result,
        context,
        |path| {
            path.segments.len() == 1
                && path
                    .segments
                    .last()
                    .is_some_and(|segment| system_functions.contains(&segment.ident.to_string()))
        },
    );
    let root = compose_root(
        &result,
        context,
        RootParts {
            inner_attributes: parsed.inner_attributes,
            imports: Vec::new(),
            optional_imports,
            items: Vec::new(),
            statements,
        },
    )?;
    result.insert(context.mod_id.to_string(), root);
    create_missing_component_sources(&mut result, context);
    rename_component_structs(&mut result, context);
    synchronize_root(&mut result, context)?;
    Ok(result)
}

pub(crate) fn synchronize_sources(
    files: &EcsSourceFiles,
    context: &EcsSourceContext<'_>,
) -> Result<EcsSourceFiles, String> {
    let mut result = files.clone();
    create_missing_component_sources(&mut result, context);
    rename_component_structs(&mut result, context);
    synchronize_root(&mut result, context)?;
    Ok(result)
}

pub(crate) fn refresh_component_sources(
    files: &EcsSourceFiles,
    context: &EcsSourceContext<'_>,
) -> Result<EcsSourceFiles, String> {
    let mut result = files.clone();
    create_missing_component_sources(&mut result, context);
    rename_component_structs(&mut result, context);
    for component in context.components {
        if let Some(source) = result.get_mut(&component_module_name(component)) {
            let imports = component_sdk_names(component);
            *source = sync_components_in_source(
                &merge_vox_mod_sdk_imports(source, &imports),
                std::slice::from_ref(component),
            );
        }
    }
    synchronize_root(&mut result, context)?;
    Ok(result)
}

pub(crate) fn create_system_source(
    system: &SystemSchemaAsset,
    context: &EcsSourceContext<'_>,
) -> Result<String, String> {
    let catalog = full_catalog(context);
    let function = generate_single_system_function(system, &catalog)?;
    let imports = system_imports(&function, context);
    Ok(join_source(&imports, &[function]))
}

pub(crate) fn refresh_system_source(
    source: &str,
    system: &SystemSchemaAsset,
    context: &EcsSourceContext<'_>,
) -> Result<String, String> {
    let catalog = full_catalog(context);
    let updated = match replace_system_signature(source, system, &catalog)? {
        Some(updated) => updated,
        None => {
            let function = generate_single_system_function(system, &catalog)?;
            format!("{}\n\n{function}\n", source.trim_end())
        }
    };
    let signature = format_system_signature(system, &catalog);
    Ok(add_missing_imports(
        &updated,
        &system_imports(&signature, context),
    ))
}

pub(crate) fn is_system_signature_current(
    source: &str,
    system: &SystemSchemaAsset,
    context: &EcsSourceContext<'_>,
) -> bool {
    let catalog = full_catalog(context);
    let function_name = sanitize_rust_ident(&system.fn_name, "custom_system");
    let expected = format!("{} {{}}", format_system_signature(system, &catalog));
    let Ok(expected) = syn::parse_str::<syn::ItemFn>(&expected) else {
        return false;
    };
    let Ok(file) = syn::parse_file(source) else {
        return false;
    };
    file.items.iter().any(|item| match item {
        syn::Item::Fn(function) => {
            function.sig.ident == function_name.as_str()
                && parameter_types(&function.sig) == parameter_types(&expected.sig)
        }
        _ => false,
    })
}

pub(crate) fn declares_function(source: &str, function_name: &str) -> bool {
    syn::parse_file(source).is_ok_and(|file| {
        file.items.iter().any(
            |item| matches!(item, syn::Item::Fn(function) if function.sig.ident == function_name),
        )
    })
}

pub(crate) fn rename_module(files: &mut EcsSourceFiles, previous: &str, current: &str) -> bool {
    if previous == current || files.contains_key(current) {
        return false;
    }
    let Some(source) = files.remove(previous) else {
        return false;
    };
    files.insert(current.to_string(), source);
    let current_stem = current.rsplit('/').next().unwrap_or(current).to_string();
    for source in files.values_mut() {
        let spans = module_reference_spans(source, previous);
        *source = replace_spans(source, &spans, &current_stem);
    }
    true
}

pub(crate) fn module_users(files: &EcsSourceFiles, name: &str) -> Vec<String> {
    files
        .iter()
        .filter(|(user, source)| {
            user.as_str() != name && !module_reference_spans(source, name).is_empty()
        })
        .map(|(user, _)| user.clone())
        .collect()
}

pub(crate) fn rename_identifier(source: &str, previous: &str, current: &str) -> String {
    let Ok(tokens) = source.parse::<TokenStream>() else {
        return source.to_string();
    };
    let mut spans = Vec::new();
    collect_identifier_spans(tokens, previous, &mut spans);
    replace_spans(source, &spans, current)
}

pub(crate) fn uses_identifier(source: &str, identifier: &str) -> bool {
    let Ok(tokens) = source.parse::<TokenStream>() else {
        return source.contains(identifier);
    };
    let mut spans = Vec::new();
    collect_identifier_spans(tokens, identifier, &mut spans);
    !spans.is_empty()
}

fn synchronize_root(
    files: &mut EcsSourceFiles,
    context: &EcsSourceContext<'_>,
) -> Result<(), String> {
    if is_unified_source(files, context) {
        return Err(format!(
            "ecs/{}.rs ainda guarda sistemas ou componentes. Separe o arquivo antes de continuar.",
            context.mod_id
        ));
    }
    let source = files.get(context.mod_id).cloned().unwrap_or_default();
    let parsed =
        parse_source(&source).map_err(|error| format!("ecs/{}.rs: {error}", context.mod_id))?;
    let items = parsed
        .items
        .iter()
        .filter(|entry| !is_generated_module(&entry.item))
        .map(|entry| entry.text.clone())
        .chain((!parsed.trailing_comments.is_empty()).then(|| parsed.trailing_comments.clone()))
        .collect();
    let statements = keep_author_statements(
        parsed.init_statements,
        &parsed.imports,
        files,
        context,
        |_| false,
    );
    let root = compose_root(
        files,
        context,
        RootParts {
            inner_attributes: parsed.inner_attributes,
            imports: parsed.imports,
            optional_imports: Vec::new(),
            items,
            statements,
        },
    )?;
    files.insert(context.mod_id.to_string(), root);
    Ok(())
}

fn compose_root(
    files: &EcsSourceFiles,
    context: &EcsSourceContext<'_>,
    parts: RootParts,
) -> Result<String, String> {
    let registered_systems: Vec<SystemSchemaAsset> = context
        .systems
        .iter()
        .filter(|system| files.contains_key(&system_module_name(system)))
        .cloned()
        .collect();
    let (catalog, components, messages) = collect_mod_requirements(
        context.components,
        &registered_systems,
        context.native_catalog,
    )?;
    let catalog_by_id = catalog
        .iter()
        .map(|schema| (schema.id.as_str(), schema))
        .collect();

    let used_by_author = identifiers_in_text(&format!(
        "{}\n{}",
        parts.items.join("\n"),
        parts.statements.join("\n")
    ));
    let mut blocks: Vec<String> = Vec::new();
    for directory in MODULE_DIRECTORIES {
        let modules = modules_in(files, directory);
        if modules.is_empty() {
            continue;
        }
        let declarations: String = modules
            .iter()
            .map(|module| format!("    pub(crate) mod {module};\n"))
            .collect();
        blocks.push(format!("mod {directory} {{\n{declarations}}}"));
    }
    blocks.extend(parts.items);

    let mut init = String::from("fn init(app: &mut App) {\n");
    for component in &components {
        init.push_str(&format!("    app.register_component::<{component}>();\n"));
    }
    for message in &messages {
        init.push_str(&format!("    app.register_message::<{message}>();\n"));
    }
    for system in &registered_systems {
        let callable = format!(
            "{}::{}",
            system_module_name(system).replace('/', "::"),
            sanitize_rust_ident(&system.fn_name, "custom_system")
        );
        init.push_str(&format_system_registration_stmt(
            system,
            &catalog_by_id,
            &callable,
        ));
    }
    for statement in parts.statements {
        init.push_str(&format!("    {statement}\n"));
    }
    init.push_str(&format!(
        "    log::info(\"{}: {INITIALIZED_LOG_MARKER}\");\n}}",
        context.mod_id
    ));
    blocks.push(init);
    blocks.push("export_mod!(init);".to_string());

    let used = identifiers_in_text(&blocks.join("\n"));
    let managed = managed_sdk_names(context);
    let mut imports: BTreeSet<ImportedName> = parts
        .imports
        .into_iter()
        .filter(|import| {
            !is_component_module_import(import)
                && (used.contains(import.visible_name())
                    || !(import.prefix == SDK_CRATE && managed.contains(&import.leaf)))
        })
        .chain(
            parts
                .optional_imports
                .into_iter()
                .filter(|import| used_by_author.contains(import.visible_name())),
        )
        .collect();
    let local_structs: BTreeMap<String, String> = context
        .components
        .iter()
        .map(|component| {
            (
                resolve_struct_name(component),
                module_path(&component_module_name(component)),
            )
        })
        .collect();
    for name in &used {
        if imports.iter().any(|import| import.visible_name() == name) {
            continue;
        }
        if let Some(path) = local_structs.get(name) {
            imports.insert(ImportedName::new(path, name));
        } else if managed.contains(name) {
            imports.insert(ImportedName::new(SDK_CRATE, name));
        }
    }

    let body = join_source(&imports, &blocks);
    if parts.inner_attributes.is_empty() {
        Ok(body)
    } else {
        Ok(format!("{}\n\n{body}", parts.inner_attributes))
    }
}

fn keep_author_statements(
    statements: Vec<ParsedStatement>,
    imports: &[ImportedName],
    files: &EcsSourceFiles,
    context: &EcsSourceContext<'_>,
    is_replaced_callable: impl Fn(&syn::Path) -> bool,
) -> Vec<String> {
    let generated_modules: BTreeSet<String> =
        context.systems.iter().map(system_module_name).collect();
    let local_structs: BTreeSet<String> =
        context.components.iter().map(resolve_struct_name).collect();
    let registered =
        collect_mod_requirements(context.components, context.systems, context.native_catalog)
            .map(|(_, components, messages)| (components, messages))
            .unwrap_or_default();

    let mut kept = Vec::new();
    let mut pending_comment = String::new();
    for entry in statements {
        let generated = match generated_call(&entry.statement) {
            Some(GeneratedCall::RegisterType(type_name)) => {
                local_structs.contains(&type_name)
                    || registered.0.contains(&type_name)
                    || registered.1.contains(&type_name)
                    || imports.iter().any(|import| {
                        import.visible_name() == type_name
                            && is_component_module_import(import)
                            && !files.contains_key(&module_name_of(&import.prefix))
                    })
            }
            Some(GeneratedCall::RunSystem(path)) => {
                let segments: Vec<String> = path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .filter(|segment| segment != "crate")
                    .collect();
                let from_generated_module =
                    segments.len() == 3 && segments[0] == SYSTEMS_DIRECTORY && {
                        let module = format!("{}/{}", segments[0], segments[1]);
                        generated_modules.contains(&module) || !files.contains_key(&module)
                    };
                from_generated_module || is_replaced_callable(&path)
            }
            None => entry.text.contains(INITIALIZED_LOG_MARKER),
        };
        if generated {
            let comment = leading_comment(&entry.text);
            if !comment.is_empty() {
                pending_comment.push_str(&comment);
                pending_comment.push_str("\n    ");
            }
        } else {
            kept.push(format!(
                "{}{}",
                std::mem::take(&mut pending_comment),
                entry.text
            ));
        }
    }
    if !pending_comment.is_empty() {
        kept.push(pending_comment.trim_end().to_string());
    }
    kept
}

fn generated_call(statement: &syn::Stmt) -> Option<GeneratedCall> {
    let syn::Stmt::Expr(syn::Expr::MethodCall(call), _) = statement else {
        return None;
    };
    match call.method.to_string().as_str() {
        "register_component" | "register_message" => {
            let argument = call.turbofish.as_ref()?.args.first()?;
            let syn::GenericArgument::Type(syn::Type::Path(type_path)) = argument else {
                return None;
            };
            Some(GeneratedCall::RegisterType(
                type_path.path.segments.last()?.ident.to_string(),
            ))
        }
        "run" | "add_system" | "add_message_system" => {
            let syn::Expr::Path(callable) = call.args.last()? else {
                return None;
            };
            Some(GeneratedCall::RunSystem(callable.path.clone()))
        }
        _ => None,
    }
}

fn assign_item_homes(parsed: &ParsedSource, context: &EcsSourceContext<'_>) -> Vec<String> {
    let mut fixed: BTreeMap<String, String> = BTreeMap::new();
    for component in context.components {
        let name = component_module_name(component);
        fixed.insert(resolve_struct_name(component), name.clone());
        for constant in component_enum_constant_names(component) {
            fixed.insert(constant, name.clone());
        }
    }
    for system in context.systems {
        fixed.insert(
            sanitize_rust_ident(&system.fn_name, "custom_system"),
            system_module_name(system),
        );
    }

    let local_names: BTreeSet<String> = parsed
        .items
        .iter()
        .filter_map(|entry| defined_name(&entry.item))
        .collect();
    let owners: Vec<Option<String>> = parsed
        .items
        .iter()
        .map(|entry| owning_name(&entry.item, &local_names))
        .collect();

    let mut reached_from: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for statement in &parsed.init_statements {
        for identifier in identifiers_of(&statement.statement) {
            if local_names.contains(&identifier) {
                reached_from
                    .entry(identifier)
                    .or_default()
                    .insert(context.mod_id.to_string());
            }
        }
    }
    loop {
        let mut changed = false;
        for (entry, owner) in parsed.items.iter().zip(&owners) {
            let sources: BTreeSet<String> = match owner {
                Some(name) => match fixed.get(name) {
                    Some(home) => BTreeSet::from([home.clone()]),
                    None => reached_from.get(name).cloned().unwrap_or_default(),
                },
                None => BTreeSet::from([COMMON_MODULE_NAME.to_string()]),
            };
            for identifier in &entry.identifiers {
                if !local_names.contains(identifier) || owner.as_ref() == Some(identifier) {
                    continue;
                }
                let reached = reached_from.entry(identifier.clone()).or_default();
                for source in &sources {
                    changed |= reached.insert(source.clone());
                }
            }
        }
        if !changed {
            break;
        }
    }

    owners
        .iter()
        .map(|owner| {
            let Some(name) = owner else {
                return COMMON_MODULE_NAME.to_string();
            };
            if let Some(home) = fixed.get(name) {
                return home.clone();
            }
            match reached_from.get(name) {
                Some(sources) if sources.len() == 1 => {
                    let only = sources.iter().next().cloned().unwrap_or_default();
                    if only == context.mod_id {
                        COMMON_MODULE_NAME.to_string()
                    } else {
                        only
                    }
                }
                _ => COMMON_MODULE_NAME.to_string(),
            }
        })
        .collect()
}

fn parse_source(source: &str) -> Result<ParsedSource, String> {
    let normalized = source.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let file = syn::parse_file(&normalized).map_err(|error| {
        let start = error.span().start();
        format!("linha {}: {error}", start.line)
    })?;
    let mut parsed = ParsedSource {
        inner_attributes: String::new(),
        imports: Vec::new(),
        items: Vec::new(),
        init_statements: Vec::new(),
        trailing_comments: String::new(),
    };
    let mut cursor = 0usize;
    if let Some(attribute) = file.attrs.last() {
        cursor = attribute.span().byte_range().end;
        parsed.inner_attributes = normalized[..cursor].trim().to_string();
    }

    let mut pending = String::new();
    for item in file.items {
        let range = item.span().byte_range();
        pending.push_str(&normalized[cursor..range.start]);
        cursor = range.end;
        match &item {
            syn::Item::Use(import) => flatten_use_tree(
                &import.tree,
                if import.leading_colon.is_some() {
                    "::"
                } else {
                    ""
                },
                &mut parsed.imports,
            ),
            syn::Item::Macro(invocation) if invocation.mac.path.is_ident("export_mod") => {
                if invocation.mac.tokens.to_string() != "init" {
                    return Err("export_mod! precisa receber a função init.".to_string());
                }
            }
            syn::Item::Fn(function) if function.sig.ident == "init" => {
                parsed.init_statements = parse_init_statements(function, &normalized)?;
            }
            _ => {
                let comment = std::mem::take(&mut pending);
                let comment = comment.trim();
                let mut text = String::new();
                if !comment.is_empty() {
                    text.push_str(comment);
                    text.push('\n');
                }
                let comment_length = text.len();
                text.push_str(&normalized[range.clone()]);
                let mut identifiers = BTreeSet::new();
                collect_identifiers(item.to_token_stream(), &mut identifiers);
                parsed.items.push(ParsedItem {
                    item,
                    text,
                    source_start: range.start,
                    comment_length,
                    identifiers,
                });
            }
        }
    }
    pending.push_str(&normalized[cursor..]);
    parsed.trailing_comments = pending.trim().to_string();
    Ok(parsed)
}

fn parse_init_statements(
    function: &syn::ItemFn,
    source: &str,
) -> Result<Vec<ParsedStatement>, String> {
    let receives_app = matches!(
        function.sig.inputs.first(),
        Some(syn::FnArg::Typed(argument))
            if matches!(&*argument.pat, syn::Pat::Ident(pattern) if pattern.ident == "app")
    );
    if !receives_app {
        return Err("a função init precisa receber o parâmetro `app`.".to_string());
    }
    let mut cursor = function.block.brace_token.span.open().byte_range().end;
    let mut statements = Vec::new();
    for statement in &function.block.stmts {
        let end = statement.span().byte_range().end;
        statements.push(ParsedStatement {
            statement: statement.clone(),
            text: source[cursor..end].trim().to_string(),
        });
        cursor = end;
    }
    Ok(statements)
}

fn flatten_use_tree(tree: &syn::UseTree, prefix: &str, imports: &mut Vec<ImportedName>) {
    match tree {
        syn::UseTree::Path(path) => {
            let joined = if prefix.is_empty() || prefix.ends_with("::") {
                format!("{prefix}{}", path.ident)
            } else {
                format!("{prefix}::{}", path.ident)
            };
            flatten_use_tree(&path.tree, &joined, imports);
        }
        syn::UseTree::Name(name) => {
            imports.push(ImportedName::new(prefix, &name.ident.to_string()));
        }
        syn::UseTree::Rename(rename) => imports.push(ImportedName {
            prefix: prefix.to_string(),
            leaf: rename.ident.to_string(),
            alias: Some(rename.rename.to_string()),
        }),
        syn::UseTree::Glob(_) => imports.push(ImportedName::new(prefix, "*")),
        syn::UseTree::Group(group) => {
            for nested in &group.items {
                flatten_use_tree(nested, prefix, imports);
            }
        }
    }
}

fn render_imports(imports: &BTreeSet<ImportedName>) -> String {
    let mut by_prefix: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for import in imports {
        by_prefix
            .entry(&import.prefix)
            .or_default()
            .push(import.rendered_leaf());
    }
    by_prefix
        .into_iter()
        .map(|(prefix, leaves)| {
            let separator = if prefix.is_empty() || prefix == "::" {
                ""
            } else {
                "::"
            };
            if prefix.is_empty() {
                return leaves.iter().map(|leaf| format!("use {leaf};\n")).collect();
            }
            match leaves.as_slice() {
                [only] if only == "self" => format!("use {prefix};\n"),
                [only] => format!("use {prefix}{separator}{only};\n"),
                _ => format!("use {prefix}{separator}{{{}}};\n", leaves.join(", ")),
            }
        })
        .collect()
}

fn join_source(imports: &BTreeSet<ImportedName>, blocks: &[String]) -> String {
    let mut source = render_imports(imports);
    let mut previous_is_single_line = false;
    for block in blocks {
        let block = block.trim_end();
        let is_single_line = !block.contains('\n');
        if !source.is_empty() && !(previous_is_single_line && is_single_line) {
            source.push('\n');
        }
        source.push_str(block);
        source.push('\n');
        previous_is_single_line = is_single_line;
    }
    source
}

fn add_missing_imports(source: &str, imports: &BTreeSet<ImportedName>) -> String {
    let mut present = Vec::new();
    if let Ok(file) = syn::parse_file(source) {
        for item in &file.items {
            if let syn::Item::Use(import) = item {
                flatten_use_tree(&import.tree, "", &mut present);
            }
        }
    }
    let missing: BTreeSet<ImportedName> = imports
        .iter()
        .filter(|import| {
            !present
                .iter()
                .any(|existing| existing.visible_name() == import.visible_name())
        })
        .cloned()
        .collect();
    let sdk_names: BTreeSet<String> = missing
        .iter()
        .filter(|import| import.prefix == SDK_CRATE)
        .map(|import| import.leaf.clone())
        .collect();
    let local: BTreeSet<ImportedName> = missing
        .into_iter()
        .filter(|import| import.prefix != SDK_CRATE)
        .collect();
    let mut updated = source.to_string();
    if !sdk_names.is_empty() {
        updated = merge_vox_mod_sdk_imports(&updated, &sdk_names);
    }
    if !local.is_empty() {
        updated = format!("{}{updated}", render_imports(&local));
    }
    updated
}

fn system_imports(code: &str, context: &EcsSourceContext<'_>) -> BTreeSet<ImportedName> {
    let used = identifiers_in_text(code);
    let local: BTreeMap<String, String> = context
        .components
        .iter()
        .map(|component| {
            (
                resolve_struct_name(component),
                module_path(&component_module_name(component)),
            )
        })
        .collect();
    let native: BTreeSet<String> = context
        .native_catalog
        .iter()
        .map(resolve_struct_name)
        .collect();
    let messages: BTreeSet<&str> = builtin_message_rust_types().collect();
    used.iter()
        .filter_map(|name| {
            if let Some(path) = local.get(name) {
                return Some(ImportedName::new(path, name));
            }
            (native.contains(name)
                || messages.contains(name.as_str())
                || SYSTEM_SDK_NAMES.contains(&name.as_str()))
            .then(|| ImportedName::new(SDK_CRATE, name))
        })
        .collect()
}

fn is_component_module_import(import: &ImportedName) -> bool {
    module_name_of(&import.prefix).starts_with(&format!("{COMPONENTS_DIRECTORY}/"))
}

fn module_name_of(path: &str) -> String {
    path.trim_start_matches("crate::").replace("::", "/")
}

fn managed_sdk_names(context: &EcsSourceContext<'_>) -> BTreeSet<String> {
    ROOT_SDK_NAMES
        .iter()
        .map(|name| name.to_string())
        .chain(builtin_message_rust_types().map(str::to_string))
        .chain(context.native_catalog.iter().map(resolve_struct_name))
        .collect()
}

fn component_sdk_names(component: &ComponentSchemaAsset) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = ["Component", "Pod", "Zeroable"]
        .into_iter()
        .map(str::to_string)
        .collect();
    if component
        .fields
        .iter()
        .any(|field| field.kind == ComponentFieldKind::Bool)
    {
        names.insert("VoxBool".to_string());
    }
    names
}

fn create_missing_component_sources(files: &mut EcsSourceFiles, context: &EcsSourceContext<'_>) {
    if is_unified_source(files, context) {
        return;
    }
    for component in context.components {
        files
            .entry(component_module_name(component))
            .or_insert_with(|| {
                let imports = component_sdk_names(component)
                    .iter()
                    .map(|name| ImportedName::new(SDK_CRATE, name))
                    .collect();
                join_source(&imports, &[generate_component_definition(component)])
            });
    }
}

fn rename_component_structs(files: &mut EcsSourceFiles, context: &EcsSourceContext<'_>) {
    for component in context.components {
        let struct_name = resolve_struct_name(component);
        if let Some(previous) = files
            .get(&component_module_name(component))
            .and_then(|source| replaced_component_struct(source, &struct_name))
        {
            for source in files.values_mut() {
                *source = rename_identifier(source, &previous, &struct_name);
            }
        }
    }
}

fn replaced_component_struct(source: &str, struct_name: &str) -> Option<String> {
    let file = syn::parse_file(source).ok()?;
    let components: Vec<String> = file
        .items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Struct(structure)
                if structure
                    .attrs
                    .iter()
                    .any(|attribute| attribute.path().is_ident("component")) =>
            {
                Some(structure.ident.to_string())
            }
            _ => None,
        })
        .collect();
    match components.as_slice() {
        [only] if only != struct_name => Some(only.clone()),
        _ => None,
    }
}

fn full_catalog(context: &EcsSourceContext<'_>) -> Vec<ComponentSchemaAsset> {
    context
        .native_catalog
        .iter()
        .chain(context.components)
        .cloned()
        .collect()
}

fn modules_in(files: &EcsSourceFiles, directory: &str) -> Vec<String> {
    files
        .keys()
        .filter_map(|name| name.split_once('/'))
        .filter(|(parent, module)| {
            *parent == directory && syn::parse_str::<syn::Ident>(module).is_ok()
        })
        .map(|(_, module)| module.to_string())
        .collect()
}

fn is_generated_module(item: &syn::Item) -> bool {
    matches!(
        item,
        syn::Item::Mod(module)
            if module.content.is_some()
                && MODULE_DIRECTORIES
                    .iter()
                    .any(|directory| module.ident == *directory)
    )
}

fn is_movable_item(item: &syn::Item) -> bool {
    matches!(
        item,
        syn::Item::Const(_)
            | syn::Item::Enum(_)
            | syn::Item::Fn(_)
            | syn::Item::Impl(_)
            | syn::Item::Static(_)
            | syn::Item::Struct(_)
            | syn::Item::Trait(_)
            | syn::Item::Type(_)
            | syn::Item::Union(_)
    )
}

fn defined_name(item: &syn::Item) -> Option<String> {
    let identifier = match item {
        syn::Item::Const(constant) => &constant.ident,
        syn::Item::Enum(enumeration) => &enumeration.ident,
        syn::Item::Fn(function) => &function.sig.ident,
        syn::Item::Static(statik) => &statik.ident,
        syn::Item::Struct(structure) => &structure.ident,
        syn::Item::Trait(definition) => &definition.ident,
        syn::Item::Type(alias) => &alias.ident,
        syn::Item::Union(union) => &union.ident,
        _ => return None,
    };
    Some(identifier.to_string()).filter(|name| name != "_")
}

fn owning_name(item: &syn::Item, local_names: &BTreeSet<String>) -> Option<String> {
    let syn::Item::Impl(implementation) = item else {
        return defined_name(item);
    };
    let implemented_type = match &*implementation.self_ty {
        syn::Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        _ => None,
    };
    let implemented_trait = implementation
        .trait_
        .as_ref()
        .and_then(|(_, path, _)| path.segments.last())
        .map(|segment| segment.ident.to_string());
    [implemented_type, implemented_trait]
        .into_iter()
        .flatten()
        .find(|name| local_names.contains(name))
}

fn text_visible_in_crate(entry: &ParsedItem) -> String {
    let mut positions = Vec::new();
    let mut mark = |visibility: &syn::Visibility, position: usize| {
        if matches!(visibility, syn::Visibility::Inherited) {
            positions.push(position - entry.source_start + entry.comment_length);
        }
    };
    match &entry.item {
        syn::Item::Const(item) => mark(&item.vis, item.const_token.span.byte_range().start),
        syn::Item::Enum(item) => mark(&item.vis, item.enum_token.span.byte_range().start),
        syn::Item::Fn(item) => mark(&item.vis, item.sig.span().byte_range().start),
        syn::Item::Static(item) => mark(&item.vis, item.static_token.span.byte_range().start),
        syn::Item::Struct(item) => {
            mark(&item.vis, item.struct_token.span.byte_range().start);
            for field in &item.fields {
                let start = match &field.ident {
                    Some(identifier) => identifier.span().byte_range().start,
                    None => field.ty.span().byte_range().start,
                };
                mark(&field.vis, start);
            }
        }
        syn::Item::Trait(item) => mark(
            &item.vis,
            item.unsafety
                .map_or(item.trait_token.span, |token| token.span)
                .byte_range()
                .start,
        ),
        syn::Item::Type(item) => mark(&item.vis, item.type_token.span.byte_range().start),
        syn::Item::Union(item) => mark(&item.vis, item.union_token.span.byte_range().start),
        syn::Item::Impl(item) if item.trait_.is_none() => {
            for member in &item.items {
                match member {
                    syn::ImplItem::Fn(function) => {
                        mark(&function.vis, function.sig.span().byte_range().start);
                    }
                    syn::ImplItem::Const(constant) => {
                        mark(&constant.vis, constant.const_token.span.byte_range().start);
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    let mut text = entry.text.clone();
    positions.sort_unstable();
    for position in positions.into_iter().rev() {
        text.insert_str(position, "pub(crate) ");
    }
    text
}

fn parameter_types(signature: &syn::Signature) -> Vec<String> {
    signature
        .inputs
        .iter()
        .map(|argument| match argument {
            syn::FnArg::Typed(typed) => typed
                .ty
                .to_token_stream()
                .to_string()
                .replace(' ', "")
                .replace(",)", ")")
                .replace(",>", ">"),
            syn::FnArg::Receiver(_) => "self".to_string(),
        })
        .collect()
}

fn identifiers_of(tokens: &impl ToTokens) -> BTreeSet<String> {
    let mut identifiers = BTreeSet::new();
    collect_identifiers(tokens.to_token_stream(), &mut identifiers);
    identifiers
}

fn identifiers_in_text(text: &str) -> BTreeSet<String> {
    let mut identifiers = BTreeSet::new();
    if let Ok(tokens) = text.parse::<TokenStream>() {
        collect_identifiers(tokens, &mut identifiers);
    }
    identifiers
}

fn collect_identifiers(tokens: TokenStream, identifiers: &mut BTreeSet<String>) {
    for token in tokens {
        match token {
            TokenTree::Ident(identifier) => {
                identifiers.insert(identifier.to_string());
            }
            TokenTree::Group(group) => collect_identifiers(group.stream(), identifiers),
            TokenTree::Literal(literal) => {
                let text = literal.to_string();
                for captured in text.split('{').skip(1) {
                    let name: String = captured
                        .chars()
                        .take_while(|character| character.is_alphanumeric() || *character == '_')
                        .collect();
                    if !name.is_empty() {
                        identifiers.insert(name);
                    }
                }
            }
            TokenTree::Punct(_) => {}
        }
    }
}

fn collect_identifier_spans(tokens: TokenStream, name: &str, spans: &mut Vec<Range<usize>>) {
    for token in tokens {
        match token {
            TokenTree::Ident(identifier) if identifier == name => {
                spans.push(identifier.span().byte_range());
            }
            TokenTree::Group(group) => collect_identifier_spans(group.stream(), name, spans),
            _ => {}
        }
    }
}

fn module_reference_spans(source: &str, name: &str) -> Vec<Range<usize>> {
    let Some((directory, module)) = name.split_once('/') else {
        return Vec::new();
    };
    let Ok(tokens) = source.parse::<TokenStream>() else {
        return Vec::new();
    };
    let mut spans = Vec::new();
    collect_module_reference_spans(tokens, directory, module, &mut spans);
    spans
}

fn collect_module_reference_spans(
    tokens: TokenStream,
    directory: &str,
    module: &str,
    spans: &mut Vec<Range<usize>>,
) {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let is_colon = |tree: Option<&TokenTree>| matches!(tree, Some(TokenTree::Punct(mark)) if mark.as_char() == ':');
    for (index, tree) in trees.iter().enumerate() {
        match tree {
            TokenTree::Ident(identifier)
                if identifier == directory
                    && is_colon(trees.get(index + 1))
                    && is_colon(trees.get(index + 2)) =>
            {
                match trees.get(index + 3) {
                    Some(TokenTree::Ident(target)) if target == module => {
                        spans.push(target.span().byte_range());
                    }
                    Some(TokenTree::Group(group)) => {
                        let mut starts_path = true;
                        for nested in group.stream() {
                            if let TokenTree::Ident(target) = &nested
                                && starts_path
                                && target == module
                            {
                                spans.push(target.span().byte_range());
                            }
                            starts_path = matches!(
                                &nested,
                                TokenTree::Punct(mark) if mark.as_char() == ','
                            );
                        }
                    }
                    _ => {}
                }
            }
            TokenTree::Group(group) => {
                collect_module_reference_spans(group.stream(), directory, module, spans);
            }
            _ => {}
        }
    }
}

fn replace_spans(source: &str, spans: &[Range<usize>], replacement: &str) -> String {
    let mut ordered = spans.to_vec();
    ordered.sort_by_key(|span| span.start);
    let mut updated = source.to_string();
    for span in ordered.into_iter().rev() {
        updated.replace_range(span, replacement);
    }
    updated
}

fn leading_comment(text: &str) -> String {
    text.lines()
        .take_while(|line| line.trim_start().starts_with("//"))
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n    ")
}

fn first_code_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs_model::{
        ComponentFieldSpec, QueryAccessMode, QueryColumnSpec, SystemStageSpec,
        native_component_catalog,
    };
    use crate::wasm_compiler::{compile_unified_mod_ecs_to_wasm, inspect_wasm_exports};

    const UNIFIED_SOURCE: &str = r#"use std::fmt::Write;
use vox_mod_sdk::{App, BlockBrokenMessage, Commands, Component, MessageReader, MessageWriter, Pod, Query, Res, Stage, Time, WorldInfo, Zeroable, export_mod, log, voxel};

// limite usado pelos dois sistemas
const SHARED_LIMIT: i32 = 4;
const PRIVATE_FACTOR: f32 = 2.0;

struct Budget {
    remaining: i32,
}

impl Budget {
    fn spend(&mut self) -> bool {
        self.remaining -= 1;
        self.remaining >= 0
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Component)]
#[component(name = "demo:burn_state")]
pub struct BurnState {
    pub fuel: f32,
}

impl Default for BurnState {
    fn default() -> Self {
        Self { fuel: 1.0f32 }
    }
}

fn burn_tick_system(
    mut query: Query<'_, &'static mut BurnState>,
    mut commands: Commands,
    time: Res<Time>,
    world: Res<WorldInfo>,
) {
    let _ = (&mut commands, &time, &world);
    let mut budget = Budget { remaining: SHARED_LIMIT };
    for state in query.iter_mut() {
        if budget.spend() {
            state.fuel = scaled(state.fuel);
        }
    }
}

fn on_break_system(
    mut query: Query<'_, ()>,
    mut commands: Commands,
    reader: MessageReader<BlockBrokenMessage>,
    mut writer: MessageWriter<BlockBrokenMessage>,
    time: Res<Time>,
) {
    let _ = (&mut query, &mut commands, &reader, &mut writer, &time);
    let mut budget = Budget { remaining: SHARED_LIMIT };
    let _ = budget.spend();
    let _ = voxel::get_block(0, 0, 0);
}

fn scaled(value: f32) -> f32 {
    let mut text = String::new();
    let _ = write!(text, "{PRIVATE_FACTOR}");
    value * PRIVATE_FACTOR
}

fn announce() {
    log::info("demo: pronto");
}

fn init(app: &mut App) {
    app.register_component::<BurnState>();
    app.register_message::<BlockBrokenMessage>();
    app.add_system(Stage::FixedSlow, burn_tick_system);
    app.on_event::<BlockBrokenMessage>().run(on_break_system);
    announce();
    log::info("demo: modulo ECS inicializado");
}

export_mod!(init);
"#;

    struct Fixture {
        components: Vec<ComponentSchemaAsset>,
        systems: Vec<SystemSchemaAsset>,
        native_catalog: Vec<ComponentSchemaAsset>,
    }

    impl Fixture {
        fn new() -> Self {
            let mut component = ComponentSchemaAsset::default_new("demo", "burn_state");
            component.fields = vec![ComponentFieldSpec::default_new(
                "fuel".to_string(),
                ComponentFieldKind::F32,
            )];
            let mut tick = SystemSchemaAsset::default_new("demo", "burn_tick");
            tick.fn_name = "burn_tick_system".to_string();
            tick.stage = SystemStageSpec::FixedSlow;
            tick.query = vec![QueryColumnSpec {
                component: component.id.clone(),
                access: QueryAccessMode::Write,
                binding: "state".to_string(),
            }];
            let mut on_break = SystemSchemaAsset::default_new("demo", "on_break");
            on_break.fn_name = "on_break_system".to_string();
            on_break.stage = SystemStageSpec::PostFixed;
            on_break.message_read = Some("vox:block_broken".to_string());
            Self {
                components: vec![component],
                systems: vec![tick, on_break],
                native_catalog: native_component_catalog(),
            }
        }

        fn context(&self) -> EcsSourceContext<'_> {
            EcsSourceContext {
                mod_id: "demo",
                components: &self.components,
                systems: &self.systems,
                native_catalog: &self.native_catalog,
            }
        }

        fn split(&self) -> EcsSourceFiles {
            let files = BTreeMap::from([("demo".to_string(), UNIFIED_SOURCE.to_string())]);
            split_unified_source(&files, &self.context()).expect("separar")
        }
    }

    #[test]
    fn split_gives_each_item_the_file_that_uses_it() {
        let fixture = Fixture::new();
        let files = fixture.split();
        assert_eq!(
            files.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "components/burn_state",
                "demo",
                "shared/common",
                "systems/burn_tick",
                "systems/on_break"
            ]
        );
        let common = &files["shared/common"];
        assert!(
            common.contains("// limite usado pelos dois sistemas\npub(crate) const SHARED_LIMIT")
        );
        assert!(common.contains("pub(crate) struct Budget {\n    pub(crate) remaining: i32,"));
        assert!(common.contains("    pub(crate) fn spend("));
        assert!(common.contains("pub(crate) fn announce()"));
        assert!(!common.contains("PRIVATE_FACTOR"));
        let tick = &files["systems/burn_tick"];
        assert!(tick.contains("use crate::components::burn_state::BurnState;"));
        assert!(tick.contains("use crate::shared::common::{Budget, SHARED_LIMIT};"));
        assert!(tick.contains("use std::fmt::Write;"));
        assert!(tick.contains("PRIVATE_FACTOR: f32 = 2.0;"));
        assert!(!tick.contains("BlockBrokenMessage"));
        let root = &files["demo"];
        assert!(root.contains("use crate::shared::common::announce;"));
        assert!(root.contains("    announce();\n"));
        assert!(
            root.contains(
                "app.add_system(Stage::FixedSlow, systems::burn_tick::burn_tick_system);"
            )
        );
        assert_eq!(root.matches("on_break_system").count(), 1);
        assert_eq!(root.matches("register_component::<BurnState>").count(), 1);
        assert_eq!(
            synchronize_sources(&files, &fixture.context()).expect("sincronizar"),
            files
        );
    }

    #[test]
    fn split_refuses_items_it_cannot_move() {
        let fixture = Fixture::new();
        let source = format!("{UNIFIED_SOURCE}\nmacro_rules! twice {{ () => {{}} }}\n");
        let files = BTreeMap::from([("demo".to_string(), source)]);
        let error = split_unified_source(&files, &fixture.context()).expect_err("recusar");
        assert!(error.contains("macro_rules! twice"));
        assert!(synchronize_sources(&files, &fixture.context()).is_err());
    }

    #[test]
    fn root_keeps_author_code_and_drops_removed_systems() {
        let mut fixture = Fixture::new();
        let mut files = fixture.split();
        files.insert(
            "systems/manual".to_string(),
            "pub(crate) fn manual_system() {}\n".to_string(),
        );
        let root = files.get_mut("demo").expect("raiz");
        *root = root.replace(
            "    announce();\n",
            "    announce();\n    // registro manual\n    app.add_system(Stage::FixedFast, systems::manual::manual_system);\n",
        );
        root.push_str("\nfn author_helper() {}\n");
        fixture
            .systems
            .retain(|system| system.id != "demo:on_break");
        files.remove("systems/on_break");

        let updated = synchronize_sources(&files, &fixture.context()).expect("sincronizar");
        let root = &updated["demo"];
        assert!(!root.contains("on_break"));
        assert!(!root.contains("mod on_break"));
        assert!(root.contains("    // registro manual\n    app.add_system(Stage::FixedFast"));
        assert!(root.contains("pub(crate) mod manual;"));
        assert!(root.contains("fn author_helper() {}"));
    }

    #[test]
    fn renaming_updates_every_reference() {
        let mut fixture = Fixture::new();
        let mut files = fixture.split();
        assert!(rename_module(&mut files, "shared/common", "shared/budget"));
        assert!(!rename_module(
            &mut files,
            "shared/budget",
            "systems/on_break"
        ));
        assert!(files["systems/on_break"].contains("use crate::shared::budget::"));
        assert_eq!(
            module_users(&files, "shared/budget"),
            ["demo", "systems/burn_tick", "systems/on_break"]
        );

        fixture.components[0].struct_name = "FlameState".to_string();
        let files = refresh_component_sources(&files, &fixture.context()).expect("componentes");
        assert!(files["components/burn_state"].contains("pub struct FlameState {"));
        assert!(files["systems/burn_tick"].contains("burn_state::FlameState;"));
        assert!(files.values().all(|source| !source.contains("BurnState")));
        assert_eq!(
            files["demo"]
                .matches("register_component::<FlameState>")
                .count(),
            1
        );
    }

    #[test]
    fn system_signature_follows_the_schema_and_keeps_the_body() {
        let mut fixture = Fixture::new();
        let files = fixture.split();
        let source = &files["systems/burn_tick"];
        assert!(is_system_signature_current(
            source,
            &fixture.systems[0],
            &fixture.context()
        ));
        fixture.systems[0].include_entity_id = true;
        let system = fixture.systems[0].clone();
        assert!(!is_system_signature_current(
            source,
            &system,
            &fixture.context()
        ));
        let updated =
            refresh_system_source(source, &system, &fixture.context()).expect("atualizar");
        assert!(is_system_signature_current(
            &updated,
            &system,
            &fixture.context()
        ));
        assert!(updated.contains("EntityId"));
        assert!(updated.contains("state.fuel = scaled(state.fuel);"));
        assert_eq!(updated.matches("use crate::components").count(), 1);
    }

    #[test]
    fn module_names_are_valid_rust_identifiers() {
        assert_eq!(module_identifier("loop"), "loop_");
        assert_eq!(module_identifier("3d tick"), "m_3d_tick");
        assert_eq!(module_identifier("Torch Fuel"), "torch_fuel");
    }

    #[test]
    fn split_module_compiles_to_wasm32() {
        let mut fixture = Fixture::new();
        fixture
            .components
            .push(ComponentSchemaAsset::default_new("demo", "extra"));
        let mut files = fixture.split();
        let mut created = SystemSchemaAsset::default_new("demo", "created");
        created.query = vec![QueryColumnSpec {
            component: "demo:extra".to_string(),
            access: QueryAccessMode::Read,
            binding: "extra".to_string(),
        }];
        files.insert(
            system_module_name(&created),
            create_system_source(&created, &fixture.context()).expect("criar"),
        );
        fixture.systems.push(created);
        let files = synchronize_sources(&files, &fixture.context()).expect("sincronizar");

        let work_root =
            std::env::temp_dir().join(format!("vox_ecs_modules_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work_root);
        let result = compile_unified_mod_ecs_to_wasm(&work_root, "demo", &files);
        assert!(result.success, "falha build wasm32: {}", result.log);
        let wasm_bytes = result.wasm_bytes.expect("bytes wasm");
        let summary = inspect_wasm_exports(&wasm_bytes).expect("exports validos");
        assert!(summary.has_memory && summary.has_mod_init && summary.has_run_system);
        let reflected = vox_vpack::wasm_reflect::parse_wasm_reflection(&wasm_bytes);
        assert!(
            reflected
                .iter()
                .any(|schema| schema.name == "demo:burn_state")
        );
        let _ = std::fs::remove_dir_all(&work_root);
    }
}
