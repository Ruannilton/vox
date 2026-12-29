use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::expr::{CompiledExpr, CompiledTemplate};
use crate::schema::{UiBundle, UiNodeDef, UiNodeKind, UiScreenDef};
use crate::style::{ThemeRegistry, UiStyleDef, UiStyleSheetDef};

#[derive(Debug, Error)]
pub enum UiSchemaError {
    #[error("erro JSON em '{name}': {message}")]
    Json { name: String, message: String },
    #[error("id de no duplicado '{node_id}' na tela '{screen_id}'")]
    DuplicateNodeId { screen_id: String, node_id: String },
    #[error("expressao invalida em '{context}': {message}")]
    InvalidExpression { context: String, message: String },
    #[error("patch invalido em '{name}': {message}")]
    InvalidPatch { name: String, message: String },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UiPatchFileDef {
    #[serde(default)]
    pub patches: Vec<UiPatchDef>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UiPatchDef {
    #[serde(default)]
    pub screen: Option<String>,
    pub target: String,
    pub op: UiPatchOp,
    #[serde(default)]
    pub order: Option<i32>,
    #[serde(default)]
    pub keep_children: bool,
    #[serde(default)]
    pub node: Option<UiNodeDef>,
    #[serde(default)]
    pub modify: Option<UiNodeModifyDef>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UiPatchOp {
    Append,
    Prepend,
    InsertBefore,
    InsertAfter,
    Modify,
    Replace,
    Remove,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct UiNodeModifyDef {
    #[serde(default)]
    pub order: Option<i32>,
    #[serde(default)]
    pub classes: Option<Vec<String>>,
    #[serde(default)]
    pub style: Option<UiStyleDef>,
    #[serde(default)]
    pub visible_when: Option<String>,
    #[serde(default)]
    pub enabled_when: Option<String>,
    #[serde(default)]
    pub tooltip: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ComposedUiBundle {
    pub theme: ThemeRegistry,
    pub screens: Vec<UiScreenDef>,
    pub warnings: Vec<String>,
}

pub fn compose_ui_bundle(bundle: &UiBundle) -> Result<ComposedUiBundle, UiSchemaError> {
    let mut theme = ThemeRegistry::new();
    for (name, raw_json) in &bundle.styles {
        let sheet: UiStyleSheetDef =
            serde_json::from_str(raw_json).map_err(|err| UiSchemaError::Json {
                name: name.clone(),
                message: err.to_string(),
            })?;
        theme.merge_stylesheet(sheet);
    }

    let mut screens: Vec<UiScreenDef> = Vec::new();
    for (name, raw_json) in &bundle.screens {
        let screen: UiScreenDef =
            serde_json::from_str(raw_json).map_err(|err| UiSchemaError::Json {
                name: name.clone(),
                message: err.to_string(),
            })?;
        if let Some(existing) = screens.iter_mut().find(|item| item.id == screen.id) {
            *existing = screen;
        } else {
            screens.push(screen);
        }
    }

    let mut warnings = Vec::new();
    for (name, raw_json) in &bundle.patches {
        let patch_file: UiPatchFileDef =
            serde_json::from_str(raw_json).map_err(|err| UiSchemaError::Json {
                name: name.clone(),
                message: err.to_string(),
            })?;
        for patch in patch_file.patches {
            let mut applied = false;
            for screen in &mut screens {
                if let Some(expected_screen) = &patch.screen
                    && &screen.id != expected_screen
                {
                    continue;
                }
                if apply_patch_to_screen(&mut screen.root, &patch, name)? {
                    applied = true;
                }
            }
            if !applied {
                warnings.push(format!(
                    "patch '{}' alvo '{}' nao encontrado",
                    name, patch.target
                ));
            }
        }
    }

    for screen in &screens {
        let mut seen_ids = HashSet::new();
        validate_node(&screen.id, &screen.root, &mut seen_ids)?;
    }

    Ok(ComposedUiBundle {
        theme,
        screens,
        warnings,
    })
}

fn target_matches(node: &UiNodeDef, target: &str) -> bool {
    if let Some(slot_name) = target.strip_prefix("slot:") {
        return node.slot.as_deref() == Some(slot_name);
    }
    node.id.as_deref() == Some(target)
}

fn apply_patch_to_screen(
    root: &mut UiNodeDef,
    patch: &UiPatchDef,
    patch_name: &str,
) -> Result<bool, UiSchemaError> {
    if target_matches(root, &patch.target) {
        return apply_patch_on_node(root, patch, patch_name);
    }
    apply_patch_in_children(&mut root.children, patch, patch_name)
}

fn apply_patch_on_node(
    node: &mut UiNodeDef,
    patch: &UiPatchDef,
    patch_name: &str,
) -> Result<bool, UiSchemaError> {
    match patch.op {
        UiPatchOp::Append => {
            let mut child = patch.node.clone().ok_or_else(|| UiSchemaError::InvalidPatch {
                name: patch_name.to_owned(),
                message: "append exige campo 'node'".to_owned(),
            })?;
            if let Some(order) = patch.order {
                child.order = order;
            }
            node.children.push(child);
            node.children.sort_by_key(|item| item.order);
            Ok(true)
        }
        UiPatchOp::Prepend => {
            let mut child = patch.node.clone().ok_or_else(|| UiSchemaError::InvalidPatch {
                name: patch_name.to_owned(),
                message: "prepend exige campo 'node'".to_owned(),
            })?;
            if let Some(order) = patch.order {
                child.order = order;
            }
            node.children.insert(0, child);
            Ok(true)
        }
        UiPatchOp::Modify => {
            let modify = patch
                .modify
                .as_ref()
                .ok_or_else(|| UiSchemaError::InvalidPatch {
                    name: patch_name.to_owned(),
                    message: "modify exige campo 'modify'".to_owned(),
                })?;
            if let Some(order) = modify.order {
                node.order = order;
            }
            if let Some(classes) = &modify.classes {
                node.classes = classes.clone();
            }
            if let Some(style) = &modify.style {
                node.style.merge_from(style);
            }
            if let Some(visible_when) = &modify.visible_when {
                node.visible_when = Some(visible_when.clone());
            }
            if let Some(enabled_when) = &modify.enabled_when {
                node.enabled_when = Some(enabled_when.clone());
            }
            if let Some(tooltip) = &modify.tooltip {
                node.tooltip = Some(tooltip.clone());
            }
            Ok(true)
        }
        UiPatchOp::Replace => {
            let mut replacement =
                patch.node.clone().ok_or_else(|| UiSchemaError::InvalidPatch {
                    name: patch_name.to_owned(),
                    message: "replace exige campo 'node'".to_owned(),
                })?;
            if patch.keep_children {
                replacement.children = std::mem::take(&mut node.children);
            }
            *node = replacement;
            Ok(true)
        }
        UiPatchOp::InsertBefore | UiPatchOp::InsertAfter | UiPatchOp::Remove => Ok(false),
    }
}

fn apply_patch_in_children(
    children: &mut Vec<UiNodeDef>,
    patch: &UiPatchDef,
    patch_name: &str,
) -> Result<bool, UiSchemaError> {
    let mut index = 0usize;
    while index < children.len() {
        if target_matches(&children[index], &patch.target) {
            match patch.op {
                UiPatchOp::InsertBefore => {
                    let new_node =
                        patch.node.clone().ok_or_else(|| UiSchemaError::InvalidPatch {
                            name: patch_name.to_owned(),
                            message: "insert_before exige campo 'node'".to_owned(),
                        })?;
                    children.insert(index, new_node);
                    return Ok(true);
                }
                UiPatchOp::InsertAfter => {
                    let new_node =
                        patch.node.clone().ok_or_else(|| UiSchemaError::InvalidPatch {
                            name: patch_name.to_owned(),
                            message: "insert_after exige campo 'node'".to_owned(),
                        })?;
                    children.insert(index + 1, new_node);
                    return Ok(true);
                }
                UiPatchOp::Remove => {
                    children.remove(index);
                    return Ok(true);
                }
                _ => return apply_patch_on_node(&mut children[index], patch, patch_name),
            }
        }
        if apply_patch_in_children(&mut children[index].children, patch, patch_name)? {
            return Ok(true);
        }
        index += 1;
    }
    Ok(false)
}

fn validate_node(
    screen_id: &str,
    node: &UiNodeDef,
    seen_ids: &mut HashSet<String>,
) -> Result<(), UiSchemaError> {
    if let Some(node_id) = &node.id
        && !seen_ids.insert(node_id.clone())
    {
        return Err(UiSchemaError::DuplicateNodeId {
            screen_id: screen_id.to_owned(),
            node_id: node_id.clone(),
        });
    }
    let context = node.id.as_deref().unwrap_or(screen_id);
    if let Some(expr) = &node.visible_when {
        CompiledExpr::parse(expr).map_err(|err| UiSchemaError::InvalidExpression {
            context: format!("{context}.visible_when"),
            message: err.to_string(),
        })?;
    }
    if let Some(expr) = &node.enabled_when {
        CompiledExpr::parse(expr).map_err(|err| UiSchemaError::InvalidExpression {
            context: format!("{context}.enabled_when"),
            message: err.to_string(),
        })?;
    }
    match &node.kind {
        UiNodeKind::Text { text, .. } => {
            CompiledTemplate::parse(text).map_err(|err| UiSchemaError::InvalidExpression {
                context: format!("{context}.text"),
                message: err.to_string(),
            })?;
        }
        UiNodeKind::ProgressBar {
            value, min, max, ..
        } => {
            CompiledExpr::parse(value).map_err(|err| UiSchemaError::InvalidExpression {
                context: format!("{context}.value"),
                message: err.to_string(),
            })?;
            if let Some(min_expr) = min {
                CompiledExpr::parse(min_expr).map_err(|err| UiSchemaError::InvalidExpression {
                    context: format!("{context}.min"),
                    message: err.to_string(),
                })?;
            }
            if let Some(max_expr) = max {
                CompiledExpr::parse(max_expr).map_err(|err| UiSchemaError::InvalidExpression {
                    context: format!("{context}.max"),
                    message: err.to_string(),
                })?;
            }
        }
        UiNodeKind::List { template, .. } => {
            validate_node(screen_id, template, seen_ids)?;
        }
        _ => {}
    }
    for child in &node.children {
        validate_node(screen_id, child, seen_ids)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_applies_append_modify_and_remove_patches() {
        let bundle = UiBundle {
            screens: vec![(
                "core:hud".to_owned(),
                r##"{
                    "id": "core:hud",
                    "layer": "hud",
                    "default_open": true,
                    "root": {
                        "id": "core:hud/root",
                        "type": "box",
                        "children": [
                            { "id": "core:hud/slot_bottom", "slot": "hud.bottom", "type": "column", "children": [] },
                            { "id": "core:hud/target", "type": "box", "children": [] }
                        ]
                    }
                }"##
                .to_owned(),
            )],
            patches: vec![(
                "mod_b:patch".to_owned(),
                r##"{
                    "patches": [
                        {
                            "screen": "core:hud",
                            "target": "slot:hud.bottom",
                            "op": "append",
                            "node": { "id": "mod_b:mana", "type": "progress_bar", "value": "ecs.player.mod_b:mana.current" }
                        },
                        {
                            "screen": "core:hud",
                            "target": "core:hud/slot_bottom",
                            "op": "modify",
                            "modify": { "style": { "gap": 8.0 } }
                        },
                        {
                            "screen": "core:hud",
                            "target": "core:hud/target",
                            "op": "remove"
                        },
                        {
                            "screen": "core:hud",
                            "target": "core:hud/missing",
                            "op": "remove"
                        }
                    ]
                }"##
                .to_owned(),
            )],
            ..Default::default()
        };

        let composed = compose_ui_bundle(&bundle).unwrap();
        assert_eq!(composed.warnings.len(), 1);
        let root = &composed.screens[0].root;
        assert_eq!(root.children.len(), 1);
        assert_eq!(root.children[0].style.gap, Some(8.0));
        assert_eq!(root.children[0].children.len(), 1);
        assert_eq!(root.children[0].children[0].id.as_deref(), Some("mod_b:mana"));
    }

    #[test]
    fn compose_rejects_duplicate_node_ids() {
        let bundle = UiBundle {
            screens: vec![(
                "core:dup".to_owned(),
                r##"{
                    "id": "core:dup",
                    "root": {
                        "id": "same",
                        "type": "box",
                        "children": [
                            { "id": "same", "type": "spacer" }
                        ]
                    }
                }"##
                .to_owned(),
            )],
            ..Default::default()
        };
        assert!(matches!(
            compose_ui_bundle(&bundle),
            Err(UiSchemaError::DuplicateNodeId { .. })
        ));
    }
}
