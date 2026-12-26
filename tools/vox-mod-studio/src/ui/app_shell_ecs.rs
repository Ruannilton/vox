use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::SearchableVec;
use gpui_kit::{AppContext, Context, Window};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::ecs_codegen::{builtin_ecs_message_options, sanitize_rust_ident};
use crate::ecs_disk::EcsSourceLedger;
use crate::ecs_modules::{
    EcsSourceContext, EcsSourceFiles, EcsSourceKind, SHARED_DIRECTORY, component_module_name,
    create_system_source, declares_function, is_system_signature_current, is_unified_source,
    module_identifier, module_users, refresh_component_sources, refresh_system_source,
    rename_identifier, rename_module, shared_module_template, split_unified_source,
    synchronize_sources, system_module_name, uses_identifier,
};
use crate::ide_project::{
    IdeLanguageProject, ecs_module_sources, open_in_vscode, prepare_language_project,
    resolve_work_root, store_ecs_module_sources, sync_ecs_sources_to_disk,
};
use crate::model::{
    ComponentFieldKind, ComponentFieldSpec, ComponentOrigin, ComponentSchemaAsset, ModProject,
    QueryAccessMode, QueryColumnSpec, ScriptLanguage, SystemSchemaAsset,
    SystemStageSpec, native_component_catalog, parse_mob_custom_components,
    write_mob_custom_components,
};
use crate::wasm_compiler::compile_unified_mod_ecs_to_wasm;
use crate::ui::app_shell::{EcsFieldRowInputs, SelectedStructureKind, StudioTab, VoxModStudioApp};
use crate::ui::component_attachments::AttachmentTarget;
use crate::ui::controls::SearchableOption;
use crate::ui::mobs_tab::sorted_mob_keys;

impl VoxModStudioApp {
    pub fn sync_ecs_component_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ecs_dynamic_subscriptions.clear();
        self.ecs_field_inputs.clear();

        let catalog = self.project.all_component_catalog();
        let selected_id = self
            .selected_ecs_component_id
            .clone()
            .filter(|id| catalog.iter().any(|comp| &comp.id == id))
            .or_else(|| catalog.first().map(|comp| comp.id.clone()));
        self.selected_ecs_component_id = selected_id.clone();

        let Some(component) = selected_id
            .as_deref()
            .and_then(|id| catalog.iter().find(|comp| comp.id == id))
            .cloned()
        else {
            self.ecs_comp_id_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.ecs_comp_struct_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.ecs_comp_display_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.ecs_comp_category_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            return;
        };

        self.ecs_comp_id_input
            .update(cx, |state, cx| state.set_value(component.id.clone(), window, cx));
        self.ecs_comp_struct_input.update(cx, |state, cx| {
            state.set_value(component.struct_name.clone(), window, cx)
        });
        self.ecs_comp_display_input.update(cx, |state, cx| {
            state.set_value(component.display_name.clone(), window, cx)
        });
        self.ecs_comp_category_input.update(cx, |state, cx| {
            state.set_value(component.category.clone(), window, cx)
        });

        let is_local = component.origin == ComponentOrigin::Local;
        for (field_index, field) in component.fields.iter().enumerate() {
            let name_input = cx.new(|cx| InputState::new(window, cx));
            let default_input = cx.new(|cx| InputState::new(window, cx));
            let enum_input = cx.new(|cx| InputState::new(window, cx));

            name_input.update(cx, |state, cx| {
                state.set_value(field.name.clone(), window, cx)
            });
            default_input.update(cx, |state, cx| {
                state.set_value(format_field_value_for_input(field.kind, &field.default), window, cx)
            });
            enum_input.update(cx, |state, cx| {
                state.set_value(field.enum_variants.join(", "), window, cx)
            });

            if is_local {
                let comp_id = component.id.clone();
                let comp_id_default = component.id.clone();
                let comp_id_enum = component.id.clone();
                let field_kind = field.kind;

                let name_sub = cx.subscribe_in(
                    &name_input,
                    window,
                    move |this, entity, event: &InputEvent, _, cx| {
                        if !matches!(event, InputEvent::Change) {
                            return;
                        }
                        let new_name = entity.read(cx).value().trim().to_string();
                        if let Some(target_comp) = this
                            .project
                            .ecs_components
                            .iter_mut()
                            .find(|item| item.id == comp_id)
                            && let Some(target_field) = target_comp.fields.get_mut(field_index)
                            && target_field.name != new_name
                        {
                            target_field.name = new_name;
                            this.mark_project_dirty();
                            this.revalidate();
                            cx.notify();
                        }
                    },
                );
                let default_sub = cx.subscribe_in(
                    &default_input,
                    window,
                    move |this, entity, event: &InputEvent, _, cx| {
                        if !matches!(event, InputEvent::Change) {
                            return;
                        }
                        let raw = entity.read(cx).value().to_string();
                        if let Some(parsed) = parse_field_value_from_input(field_kind, &raw)
                            && let Some(target_comp) = this
                                .project
                                .ecs_components
                                .iter_mut()
                                .find(|item| item.id == comp_id_default)
                            && let Some(target_field) = target_comp.fields.get_mut(field_index)
                            && target_field.default != parsed
                        {
                            target_field.default = parsed;
                            this.mark_project_dirty();
                            this.revalidate();
                            cx.notify();
                        }
                    },
                );
                let enum_sub = cx.subscribe_in(
                    &enum_input,
                    window,
                    move |this, entity, event: &InputEvent, _, cx| {
                        if !matches!(event, InputEvent::Change) {
                            return;
                        }
                        let variants: Vec<String> = entity
                            .read(cx)
                            .value()
                            .split(',')
                            .map(str::trim)
                            .filter(|part| !part.is_empty())
                            .map(ToString::to_string)
                            .collect();
                        if let Some(target_comp) = this
                            .project
                            .ecs_components
                            .iter_mut()
                            .find(|item| item.id == comp_id_enum)
                            && let Some(target_field) = target_comp.fields.get_mut(field_index)
                            && target_field.enum_variants != variants
                        {
                            target_field.enum_variants = variants;
                            this.mark_project_dirty();
                            this.revalidate();
                            cx.notify();
                        }
                    },
                );

                self.ecs_dynamic_subscriptions.push(name_sub);
                self.ecs_dynamic_subscriptions.push(default_sub);
                self.ecs_dynamic_subscriptions.push(enum_sub);
            }

            self.ecs_field_inputs.push(EcsFieldRowInputs {
                name: name_input,
                default: default_input,
                enum_variants: enum_input,
            });
        }
    }

    pub fn create_new_ecs_component(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mod_id = self.project.manifest.id.clone();
        let mut index = self.project.ecs_components.len() + 1;
        let stem = loop {
            let candidate = format!("componente_{index}");
            let full_id = format!("{mod_id}:{candidate}");
            if !self
                .project
                .ecs_components
                .iter()
                .any(|item| item.id == full_id)
            {
                break candidate;
            }
            index += 1;
        };
        let component = ComponentSchemaAsset::default_new(&mod_id, &stem);
        let new_id = component.id.clone();
        self.project.ecs_components.push(component);
        self.selected_ecs_component_id = Some(new_id.clone());
        self.sync_system_init_registration();
        self.mark_project_dirty();
        self.revalidate();
        self.sync_ecs_component_inputs(window, cx);
        self.status_message = format!("Componente '{new_id}' criado");
        cx.notify();
    }

    pub fn duplicate_selected_ecs_component(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selected_id) = self.selected_ecs_component_id.clone() else {
            return;
        };
        let Some(mut copy) = self.project.find_component_schema(&selected_id) else {
            return;
        };
        let mod_id = self.project.manifest.id.clone();
        let base_stem = copy.stem().to_string();
        let mut suffix = 1usize;
        let new_stem = loop {
            let candidate = if suffix == 1 {
                format!("{base_stem}_copia")
            } else {
                format!("{base_stem}_copia_{suffix}")
            };
            let full_id = format!("{mod_id}:{candidate}");
            if !self
                .project
                .ecs_components
                .iter()
                .any(|item| item.id == full_id)
            {
                break candidate;
            }
            suffix += 1;
        };
        copy.origin = ComponentOrigin::Local;
        copy.id = format!("{mod_id}:{new_stem}");
        copy.struct_name = format!("{}Copia", copy.struct_name);
        let copy_id = copy.id.clone();
        self.project.ecs_components.push(copy);
        self.selected_ecs_component_id = Some(copy_id.clone());
        self.sync_system_init_registration();
        self.mark_project_dirty();
        self.revalidate();
        self.sync_ecs_component_inputs(window, cx);
        self.status_message = format!("Componente duplicado como '{copy_id}'");
        cx.notify();
    }

    pub fn delete_selected_ecs_component(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selected_id) = self.selected_ecs_component_id.clone() else {
            return;
        };
        let Some(pos) = self
            .project
            .ecs_components
            .iter()
            .position(|item| item.id == selected_id)
        else {
            return;
        };
        let usages = self.project.component_usages(&selected_id);
        let removed = self.project.ecs_components.remove(pos);
        self.remove_ecs_source(&component_module_name(&removed));
        self.selected_ecs_component_id = self
            .project
            .ecs_components
            .get(pos.min(self.project.ecs_components.len().saturating_sub(1)))
            .map(|item| item.id.clone());
        self.mark_project_dirty();
        self.revalidate();
        self.sync_ecs_component_inputs(window, cx);
        if usages.is_empty() {
            self.status_message = format!("Componente '{selected_id}' excluído");
        } else {
            self.status_message = format!(
                "Componente '{selected_id}' excluído ({} uso(s) pendente(s))",
                usages.len()
            );
        }
        cx.notify();
    }

    pub fn add_field_to_selected_ecs_component(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selected_id) = self.selected_ecs_component_id.clone() else {
            return;
        };
        let Some(component) = self
            .project
            .ecs_components
            .iter_mut()
            .find(|item| item.id == selected_id)
        else {
            return;
        };
        component.is_tag = false;
        let next_idx = component.fields.len() + 1;
        component.fields.push(ComponentFieldSpec {
            name: format!("campo_{next_idx}"),
            kind: ComponentFieldKind::F32,
            default: json!(0.0),
            enum_variants: Vec::new(),
            min: None,
            max: None,
            step: None,
            tooltip: None,
        });
        self.mark_project_dirty();
        self.revalidate();
        self.sync_ecs_component_inputs(window, cx);
        cx.notify();
    }

    pub fn set_selected_ecs_component_tag(
        &mut self,
        is_tag: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selected_id) = self.selected_ecs_component_id.clone() else {
            return;
        };
        let Some(component) = self
            .project
            .ecs_components
            .iter_mut()
            .find(|item| item.id == selected_id)
        else {
            return;
        };
        component.is_tag = is_tag;
        if is_tag {
            component.fields.clear();
        }
        self.mark_project_dirty();
        self.revalidate();
        self.sync_ecs_component_inputs(window, cx);
        cx.notify();
    }

    pub fn toggle_ecs_component_target(
        &mut self,
        target: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(selected_id) = self.selected_ecs_component_id.clone() else {
            return;
        };
        let Some(component) = self
            .project
            .ecs_components
            .iter_mut()
            .find(|item| item.id == selected_id)
        else {
            return;
        };
        if enabled {
            if !component.allowed_targets.iter().any(|item| item == target) {
                component.allowed_targets.push(target.to_string());
            }
        } else {
            component.allowed_targets.retain(|item| item != target);
        }
        self.mark_project_dirty();
        self.revalidate();
        cx.notify();
    }

    pub fn cycle_ecs_component_field_kind(
        &mut self,
        field_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selected_id) = self.selected_ecs_component_id.clone() else {
            return;
        };
        let Some(component) = self
            .project
            .ecs_components
            .iter_mut()
            .find(|item| item.id == selected_id)
        else {
            return;
        };
        let Some(field) = component.fields.get_mut(field_index) else {
            return;
        };
        let all = ComponentFieldKind::all();
        let current_pos = all
            .iter()
            .position(|kind| *kind == field.kind)
            .unwrap_or(0);
        let next_kind = all[(current_pos + 1) % all.len()];
        field.kind = next_kind;
        field.default = next_kind.default_json_value();
        if next_kind != ComponentFieldKind::Enum {
            field.enum_variants.clear();
        }
        self.mark_project_dirty();
        self.revalidate();
        self.sync_ecs_component_inputs(window, cx);
        cx.notify();
    }

    pub fn remove_ecs_component_field(
        &mut self,
        field_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(selected_id) = self.selected_ecs_component_id.clone() else {
            return;
        };
        let Some(component) = self
            .project
            .ecs_components
            .iter_mut()
            .find(|item| item.id == selected_id)
        else {
            return;
        };
        if field_index >= component.fields.len() {
            return;
        }
        component.fields.remove(field_index);
        self.mark_project_dirty();
        self.revalidate();
        self.sync_ecs_component_inputs(window, cx);
        cx.notify();
    }

    pub fn sync_active_tab_attachments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = match self.active_tab {
            StudioTab::Blocks => {
                if self.project.blocks.is_empty() {
                    None
                } else {
                    Some(AttachmentTarget::Block(
                        self.selected_block_index
                            .min(self.project.blocks.len().saturating_sub(1)),
                    ))
                }
            }
            StudioTab::Structures => match self.selected_structure {
                SelectedStructureKind::Static(idx) => {
                    if idx < self.project.static_structures.len() {
                        Some(AttachmentTarget::StaticStructure(idx))
                    } else {
                        None
                    }
                }
                SelectedStructureKind::Procedural(idx) => {
                    if idx < self.project.procedural_structures.len() {
                        Some(AttachmentTarget::ProceduralStructure(idx))
                    } else {
                        None
                    }
                }
                SelectedStructureKind::Wfc(_) => None,
            },
            StudioTab::Mobs => {
                let keys = sorted_mob_keys(&self.project);
                keys.get(self.selected_mob_index.min(keys.len().saturating_sub(1)))
                    .cloned()
                    .map(AttachmentTarget::Mob)
            }
            _ => None,
        };
        if let Some(target) = target {
            self.sync_component_attachments_controls(target, window, cx);
        }
        self.sync_event_bind_select_for_active_tab(window, cx);
    }

    pub fn sync_component_attachments_controls(
        &mut self,
        target: AttachmentTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.attachment_dynamic_subscriptions.clear();
        self.attachment_field_inputs.clear();

        let attached = read_project_target_components(&self.project, &target);
        let catalog = self.project.all_component_catalog();
        let available_options: Vec<SearchableOption> = catalog
            .iter()
            .filter(|schema| schema.allows_target(target.target_tag()))
            .filter(|schema| !attached.contains_key(&schema.id))
            .map(|schema| {
                let label = if schema.display_name.is_empty() {
                    schema.id.clone()
                } else {
                    format!("{} ({})", schema.display_name, schema.id)
                };
                SearchableOption::new(schema.id.clone(), label)
            })
            .collect();

        let first_value = available_options.first().map(|opt| opt.value.clone());
        self.component_attach_select.update(cx, |select, cx| {
            select.set_items(SearchableVec::new(available_options), window, cx);
            if let Some(val) = first_value.as_ref() {
                select.set_selected_value(val, window, cx);
            }
        });

        let prefix = target.cache_prefix();
        for (comp_id, comp_value) in attached {
            let Some(schema) = catalog.iter().find(|item| item.id == comp_id) else {
                continue;
            };
            for field in &schema.fields {
                if field.kind == ComponentFieldKind::Bool {
                    continue;
                }
                let input_key = format!("{prefix}::{comp_id}::{}", field.name);
                let current_value = comp_value
                    .get(&field.name)
                    .cloned()
                    .unwrap_or_else(|| field.default.clone());
                let text = format_field_value_for_input(field.kind, &current_value);
                let input_entity = cx.new(|cx| InputState::new(window, cx));
                input_entity.update(cx, |state, cx| state.set_value(text, window, cx));

                let sub_target = target.clone();
                let sub_comp_id = comp_id.clone();
                let sub_field_name = field.name.clone();
                let sub_kind = field.kind;
                let subscription = cx.subscribe_in(
                    &input_entity,
                    window,
                    move |this, entity, event: &InputEvent, _, cx| {
                        if !matches!(event, InputEvent::Change) {
                            return;
                        }
                        let raw = entity.read(cx).value().to_string();
                        if let Some(parsed) = parse_field_value_from_input(sub_kind, &raw) {
                            this.update_attachment_field_value(
                                sub_target.clone(),
                                &sub_comp_id,
                                &sub_field_name,
                                parsed,
                                cx,
                            );
                        }
                    },
                );
                self.attachment_dynamic_subscriptions.push(subscription);
                self.attachment_field_inputs.insert(input_key, input_entity);
            }
        }
    }

    pub fn attach_component_to_target(
        &mut self,
        target: AttachmentTarget,
        comp_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(schema) = self.project.find_component_schema(comp_id) else {
            return;
        };
        let defaults = schema.default_object_value();
        mutate_project_target_components(&mut self.project, &target, |map| {
            map.insert(comp_id.to_string(), defaults);
        });
        self.mark_project_dirty();
        self.revalidate();
        self.sync_component_attachments_controls(target, window, cx);
        cx.notify();
    }

    pub fn remove_component_from_target(
        &mut self,
        target: AttachmentTarget,
        comp_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        mutate_project_target_components(&mut self.project, &target, |map| {
            map.remove(comp_id);
        });
        self.mark_project_dirty();
        self.revalidate();
        self.sync_component_attachments_controls(target, window, cx);
        cx.notify();
    }

    pub fn reset_component_to_defaults(
        &mut self,
        target: AttachmentTarget,
        comp_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(schema) = self.project.find_component_schema(comp_id) else {
            return;
        };
        let defaults = schema.default_object_value();
        mutate_project_target_components(&mut self.project, &target, |map| {
            map.insert(comp_id.to_string(), defaults);
        });
        self.mark_project_dirty();
        self.revalidate();
        self.sync_component_attachments_controls(target, window, cx);
        cx.notify();
    }

    pub fn update_attachment_field_value(
        &mut self,
        target: AttachmentTarget,
        comp_id: &str,
        field_name: &str,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        mutate_project_target_components(&mut self.project, &target, |map| {
            let entry = map
                .entry(comp_id.to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if !entry.is_object() {
                *entry = Value::Object(Map::new());
            }
            if let Some(obj) = entry.as_object_mut() {
                obj.insert(field_name.to_string(), value);
            }
        });
        self.mark_project_dirty();
        self.revalidate();
        cx.notify();
    }

    pub(crate) fn split_ecs_sources_on_load(&mut self) {
        let sources = ecs_module_sources(&self.project);
        self.ecs_ledger = match self.project.source_path.as_deref() {
            Some(path) if path.is_dir() => {
                EcsSourceLedger::new(&resolve_work_root(&self.project), sources.clone())
            }
            _ => EcsSourceLedger::default(),
        };
        self.ecs_wasm_stale = false;
        self.ecs_last_compile_log = String::new();
        self.selected_ecs_source = self.project.manifest.id.clone();
        if self.is_ecs_source_unified() {
            self.split_ecs_sources();
        }
    }

    pub(crate) fn split_ecs_sources(&mut self) {
        let mod_id = self.project.manifest.id.clone();
        let sources = ecs_module_sources(&self.project);
        let split = split_unified_source(&sources, &ecs_context(&self.project, &native_component_catalog()));
        match split {
            Ok(files) => {
                let created = files.len().saturating_sub(sources.len());
                self.store_ecs_sources(files);
                self.mark_project_dirty();
                self.ecs_last_compile_log = format!(
                    "ecs/{mod_id}.rs foi separado em mais {created} arquivos. Nada mudou no disco ainda: salve o mod para gravar, ou feche sem salvar para manter o arquivo único."
                );
                self.status_message = format!(
                    "Código ECS separado em {created} arquivos; salve o mod para gravar"
                );
            }
            Err(error) => {
                self.ecs_last_compile_log = format!(
                    "Não foi possível separar ecs/{mod_id}.rs em arquivos. O código continua como estava.\n{error}"
                );
                self.status_message = format!("ecs/{mod_id}.rs continua em um arquivo só");
            }
        }
    }

    pub(crate) fn is_ecs_source_unified(&self) -> bool {
        is_unified_source(
            &ecs_module_sources(&self.project),
            &ecs_context(&self.project, &native_component_catalog()),
        )
    }

    pub(crate) fn ecs_source_names(&self) -> Vec<String> {
        let mod_id = &self.project.manifest.id;
        let mut names: Vec<String> = ecs_module_sources(&self.project).into_keys().collect();
        names.sort_by_key(|name| {
            let position = match EcsSourceKind::of(name, mod_id) {
                EcsSourceKind::ModuleRoot => 0,
                EcsSourceKind::Shared => 1,
                EcsSourceKind::Component => 2,
                EcsSourceKind::System => 3,
                EcsSourceKind::Standalone => 4,
            };
            (position, name.clone())
        });
        names
    }

    pub(crate) fn selected_ecs_system(&self) -> Option<SystemSchemaAsset> {
        self.project
            .all_system_catalog()
            .get(self.selected_ecs_system_index)
            .cloned()
    }

    pub(crate) fn active_ecs_source_name(&self) -> Option<String> {
        let name = if self.ecs_sub_mode == 2 {
            self.selected_ecs_source.clone()
        } else {
            self.selected_ecs_system()
                .filter(|system| system.origin == ComponentOrigin::Local)
                .map(|system| system_module_name(&system))?
        };
        ecs_module_sources(&self.project)
            .contains_key(&name)
            .then_some(name)
    }

    pub(crate) fn is_selected_ecs_signature_current(&self) -> bool {
        let Some(system) = self.selected_ecs_system() else {
            return true;
        };
        ecs_module_sources(&self.project)
            .get(&system_module_name(&system))
            .is_none_or(|source| {
                is_system_signature_current(
                    source,
                    &system,
                    &ecs_context(&self.project, &native_component_catalog()),
                )
            })
    }

    pub(crate) fn ecs_source_users(&self, name: &str) -> Vec<String> {
        module_users(&ecs_module_sources(&self.project), name)
    }

    fn store_ecs_sources(&mut self, files: EcsSourceFiles) {
        if files != ecs_module_sources(&self.project) {
            store_ecs_module_sources(&mut self.project, files);
            self.ecs_wasm_stale = true;
        }
    }

    fn synchronize_ecs_sources(&mut self) -> bool {
        self.update_ecs_sources(synchronize_sources)
    }

    fn update_ecs_sources(
        &mut self,
        update: impl FnOnce(&EcsSourceFiles, &EcsSourceContext<'_>) -> Result<EcsSourceFiles, String>,
    ) -> bool {
        let updated = update(
            &ecs_module_sources(&self.project),
            &ecs_context(&self.project, &native_component_catalog()),
        );
        match updated {
            Ok(files) => {
                self.store_ecs_sources(files);
                true
            }
            Err(error) => {
                self.ecs_last_compile_log = format!("Falha ao atualizar o código ECS:\n{error}");
                self.status_message = "Erro ao atualizar o código ECS (veja o console)".to_string();
                false
            }
        }
    }

    fn has_ecs_sources(&self) -> bool {
        !ecs_module_sources(&self.project).is_empty()
    }

    pub(crate) fn remove_ecs_source(&mut self, name: &str) {
        let mut files = ecs_module_sources(&self.project);
        if files.remove(name).is_some() {
            self.store_ecs_sources(files);
            self.synchronize_ecs_sources();
        }
    }

    pub(crate) fn restore_saved_ecs_source(&mut self, name: &str) {
        let saved = self
            .saved_ecs_scripts
            .iter()
            .find(|script| script.name == name && script.language == ScriptLanguage::Rust)
            .map(|script| script.source.clone());
        let mut files = ecs_module_sources(&self.project);
        match saved {
            Some(source) => files.insert(name.to_string(), source),
            None => files.remove(name),
        };
        self.store_ecs_sources(files);
        if EcsSourceKind::of(name, &self.project.manifest.id) != EcsSourceKind::ModuleRoot {
            self.synchronize_ecs_sources();
        }
    }

    pub(crate) fn add_ecs_system(
        &mut self,
        system: SystemSchemaAsset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project.ecs_systems.push(system);
        self.selected_ecs_system_index = self.project.ecs_systems.len().saturating_sub(1);
        if !self.is_ecs_source_unified() {
            self.create_selected_ecs_system_source();
        }
        self.mark_project_dirty();
        self.sync_ecs_system_inputs(window, cx);
        self.sync_ecs_unified_editor(window, cx);
    }

    pub(crate) fn create_selected_ecs_system_source(&mut self) -> bool {
        let Some(system) = self.selected_ecs_system() else {
            return false;
        };
        let name = system_module_name(&system);
        self.update_ecs_sources(|files, context| {
            let mut files = files.clone();
            if !files.contains_key(&name) {
                files.insert(name, create_system_source(&system, context)?);
            }
            synchronize_sources(&files, context)
        })
    }

    pub(crate) fn duplicate_ecs_system(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(original) = self.project.ecs_systems.get(index).cloned() else {
            return;
        };
        let mut copy = original.clone();
        copy.id = self.unused_ecs_system_id(&format!("{}_copia", original.stem()));
        copy.fn_name = format!("{}_system", copy.stem());
        let mut files = ecs_module_sources(&self.project);
        if let Some(source) = files.get(&system_module_name(&original)).cloned() {
            let source = rename_identifier(
                &source,
                &sanitize_rust_ident(&original.fn_name, "custom_system"),
                &sanitize_rust_ident(&copy.fn_name, "custom_system"),
            );
            files.insert(system_module_name(&copy), source);
            self.store_ecs_sources(files);
        }
        self.status_message = format!("Sistema duplicado como '{}'", copy.id);
        self.add_ecs_system(copy, window, cx);
        cx.notify();
    }

    fn unused_ecs_system_id(&self, stem: &str) -> String {
        let mod_id = &self.project.manifest.id;
        let mut candidate = format!("{mod_id}:{stem}");
        let mut suffix = 2usize;
        while self
            .project
            .ecs_systems
            .iter()
            .any(|system| system.id == candidate)
        {
            candidate = format!("{mod_id}:{stem}_{suffix}");
            suffix += 1;
        }
        candidate
    }

    pub(crate) fn rename_selected_ecs_system(&mut self, new_id: String, cx: &mut Context<Self>) {
        let index = self.selected_ecs_system_index;
        let Some(system) = self.project.ecs_systems.get(index).cloned() else {
            return;
        };
        if new_id.is_empty() || system.id == new_id {
            return;
        }
        let previous = system_module_name(&system);
        let mut renamed = system;
        renamed.id = new_id;
        let current = system_module_name(&renamed);
        let is_taken = self
            .project
            .ecs_systems
            .iter()
            .enumerate()
            .any(|(other, item)| other != index && system_module_name(item) == current);
        let mut files = ecs_module_sources(&self.project);
        if is_taken || previous != current && files.contains_key(&current) {
            self.status_message = format!("ecs/{current}.rs já é de outro sistema");
            cx.notify();
            return;
        }
        self.project.ecs_systems[index] = renamed;
        if rename_module(&mut files, &previous, &current) {
            self.store_ecs_sources(files);
            self.synchronize_ecs_sources();
        }
        self.mark_project_dirty();
        cx.notify();
    }

    pub(crate) fn rename_selected_ecs_function(
        &mut self,
        new_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.selected_ecs_system_index;
        let Some(system) = self.project.ecs_systems.get(index).cloned() else {
            return;
        };
        if new_name.is_empty() || system.fn_name == new_name {
            return;
        }
        let previous = sanitize_rust_ident(&system.fn_name, "custom_system");
        let current = sanitize_rust_ident(&new_name, "custom_system");
        let module = system_module_name(&system);
        let mut files = ecs_module_sources(&self.project);
        let mut source_changed = false;
        if let Some(source) = files.get_mut(&module)
            && previous != current
            && declares_function(source, &previous)
        {
            if uses_identifier(source, &current) {
                self.status_message = format!("'{current}' já é usado em ecs/{module}.rs");
                cx.notify();
                return;
            }
            *source = rename_identifier(source, &previous, &current);
            source_changed = true;
        }
        self.project.ecs_systems[index].fn_name = new_name;
        if source_changed {
            self.store_ecs_sources(files);
        }
        if self.has_ecs_sources() && !self.is_ecs_source_unified() {
            self.synchronize_ecs_sources();
        }
        self.mark_project_dirty();
        self.sync_ecs_unified_editor(window, cx);
        cx.notify();
    }

    pub(crate) fn rename_selected_ecs_component(&mut self, new_id: String, cx: &mut Context<Self>) {
        let Some(current_id) = self.selected_ecs_component_id.clone() else {
            return;
        };
        if new_id.is_empty() || new_id == current_id {
            return;
        }
        let Some(index) = self
            .project
            .ecs_components
            .iter()
            .position(|item| item.id == current_id)
        else {
            return;
        };
        let previous = component_module_name(&self.project.ecs_components[index]);
        let mut renamed = self.project.ecs_components[index].clone();
        renamed.id = new_id.clone();
        let current = component_module_name(&renamed);
        let is_taken = self
            .project
            .ecs_components
            .iter()
            .enumerate()
            .any(|(other, item)| other != index && component_module_name(item) == current);
        let mut files = ecs_module_sources(&self.project);
        if is_taken || previous != current && files.contains_key(&current) {
            self.status_message = format!("ecs/{current}.rs já é de outro componente");
            cx.notify();
            return;
        }
        self.project.ecs_components[index] = renamed;
        for system in &mut self.project.ecs_systems {
            for column in &mut system.query {
                if column.component == current_id {
                    column.component.clone_from(&new_id);
                }
            }
        }
        self.selected_ecs_component_id = Some(new_id.clone());
        let renamed_module = rename_module(&mut files, &previous, &current);
        if let Some(source) = files.get_mut(&current) {
            *source = source.replace(
                &format!("#[component(name = \"{current_id}\")]"),
                &format!("#[component(name = \"{new_id}\")]"),
            );
            self.store_ecs_sources(files);
        }
        if renamed_module {
            self.synchronize_ecs_sources();
        }
        self.mark_project_dirty();
        self.revalidate();
        cx.notify();
    }

    pub(crate) fn create_shared_ecs_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut files = ecs_module_sources(&self.project);
        let mut suffix = 1usize;
        let name = loop {
            let candidate = format!("{SHARED_DIRECTORY}/funcoes_{suffix}");
            if !files.contains_key(&candidate) {
                break candidate;
            }
            suffix += 1;
        };
        files.insert(name.clone(), shared_module_template(&name));
        self.store_ecs_sources(files);
        self.synchronize_ecs_sources();
        self.mark_project_dirty();
        self.status_message = format!("Arquivo ecs/{name}.rs criado");
        self.select_ecs_source(name, window, cx);
    }

    pub(crate) fn duplicate_shared_ecs_source(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !name.starts_with(&format!("{SHARED_DIRECTORY}/")) {
            self.status_message =
                "Duplique o sistema ou o componente na lista dele".to_string();
            cx.notify();
            return;
        }
        let mut files = ecs_module_sources(&self.project);
        let Some(source) = files.get(name).cloned() else {
            return;
        };
        let mut copy = format!("{name}_copia");
        while files.contains_key(&copy) {
            copy.push_str("_copia");
        }
        files.insert(copy.clone(), source);
        self.store_ecs_sources(files);
        self.synchronize_ecs_sources();
        self.mark_project_dirty();
        self.select_ecs_source(copy, window, cx);
    }

    pub(crate) fn delete_ecs_source(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_schema = self
            .project
            .ecs_systems
            .iter()
            .map(system_module_name)
            .chain(self.project.ecs_components.iter().map(component_module_name))
            .any(|module| module == name);
        if has_schema || name == self.project.manifest.id {
            self.status_message = if has_schema {
                "Exclua o sistema ou o componente na lista dele".to_string()
            } else {
                "A raiz do módulo não pode ser excluída".to_string()
            };
            cx.notify();
            return;
        }
        let users = self.ecs_source_users(name);
        self.remove_ecs_source(name);
        self.mark_project_dirty();
        self.status_message = if users.is_empty() {
            format!("Arquivo ecs/{name}.rs excluído")
        } else {
            format!("Arquivo ecs/{name}.rs excluído; ainda usado em {}", users.join(", "))
        };
        self.select_ecs_source(self.project.manifest.id.clone(), window, cx);
    }

    pub(crate) fn rename_selected_shared_source(
        &mut self,
        new_stem: &str,
        cx: &mut Context<Self>,
    ) {
        let previous = self.selected_ecs_source.clone();
        if new_stem.trim().is_empty()
            || !previous.starts_with(&format!("{SHARED_DIRECTORY}/"))
        {
            return;
        }
        let current = format!("{SHARED_DIRECTORY}/{}", module_identifier(new_stem));
        if current == previous {
            return;
        }
        let mut files = ecs_module_sources(&self.project);
        if !rename_module(&mut files, &previous, &current) {
            self.status_message = format!("ecs/{current}.rs já existe");
            cx.notify();
            return;
        }
        self.store_ecs_sources(files);
        self.selected_ecs_source = current;
        self.synchronize_ecs_sources();
        self.mark_project_dirty();
        cx.notify();
    }

    pub(crate) fn select_ecs_source(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_ecs_source = name;
        self.sync_ecs_unified_editor(window, cx);
        cx.notify();
    }

    pub(crate) fn pull_external_ecs_edits(&mut self) -> Vec<String> {
        let work_root = resolve_work_root(&self.project);
        let mut files = ecs_module_sources(&self.project);
        let edits = self.ecs_ledger.pull_external_edits(&work_root, &mut files);
        if !edits.updated.is_empty() {
            self.store_ecs_sources(files);
        }
        edits.conflicts
    }

    pub(crate) fn remove_replaced_ecs_schemas(&self, root: &Path) {
        let current_systems: BTreeSet<String> = self
            .project
            .ecs_systems
            .iter()
            .map(SystemSchemaAsset::stem)
            .collect();
        for system in &self.saved_ecs_systems {
            if !current_systems.contains(&system.stem()) {
                remove_unchanged_schema(
                    &root.join(format!("ecs/systems/{}.system.json", system.stem())),
                    system,
                );
            }
        }
        let current_components: BTreeSet<String> = self
            .project
            .ecs_components
            .iter()
            .map(ComponentSchemaAsset::stem)
            .collect();
        for component in &self.saved_ecs_components {
            if !current_components.contains(&component.stem()) {
                remove_unchanged_schema(
                    &root.join(format!("ecs/components/{}.component.json", component.stem())),
                    component,
                );
            }
        }
    }

    pub(crate) fn write_ecs_sources(&mut self, root: &Path) -> Result<(), String> {
        sync_ecs_sources_to_disk(&self.project, root)?;
        self.saved_ecs_scripts.clone_from(&self.project.ecs_scripts);
        self.record_ecs_sources_written();
        Ok(())
    }

    pub(crate) fn record_ecs_sources_written(&mut self) {
        let work_root = resolve_work_root(&self.project);
        self.ecs_ledger
            .record_written(&work_root, &ecs_module_sources(&self.project));
    }

    pub fn sync_ecs_system_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let catalog = self.project.all_component_catalog();
        let col_options: Vec<SearchableOption> = catalog
            .iter()
            .map(|schema| {
                let label = if schema.display_name.is_empty() {
                    schema.id.clone()
                } else {
                    format!("{} ({})", schema.display_name, schema.id)
                };
                SearchableOption::new(schema.id.clone(), label)
            })
            .collect();
        let first_col = col_options.first().map(|opt| opt.value.clone());
        self.ecs_sys_add_col_select.update(cx, |select, cx| {
            select.set_items(SearchableVec::new(col_options), window, cx);
            if let Some(val) = first_col.as_ref() {
                select.set_selected_value(val, window, cx);
            }
        });

        let mut msg_options = vec![SearchableOption::new("", "(nenhuma)")];
        for (id, label) in builtin_ecs_message_options() {
            msg_options.push(SearchableOption::new(id, label));
        }
        let msg_options_write = msg_options.clone();
        self.ecs_sys_msg_read_select.update(cx, |select, cx| {
            select.set_items(SearchableVec::new(msg_options), window, cx);
        });
        self.ecs_sys_msg_write_select.update(cx, |select, cx| {
            select.set_items(SearchableVec::new(msg_options_write), window, cx);
        });

        let Some(system) = self
            .project
            .all_system_catalog()
            .get(self.selected_ecs_system_index)
            .cloned()
        else {
            self.ecs_sys_id_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.ecs_sys_fn_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.ecs_sys_period_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.ecs_sys_phase_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            return;
        };

        self.ecs_sys_id_input
            .update(cx, |state, cx| state.set_value(system.id.clone(), window, cx));
        self.ecs_sys_fn_input.update(cx, |state, cx| {
            state.set_value(system.fn_name.clone(), window, cx)
        });
        if let SystemStageSpec::FixedCustomInterval { period, phase } = system.stage {
            self.ecs_sys_period_input
                .update(cx, |state, cx| state.set_value(period.to_string(), window, cx));
            self.ecs_sys_phase_input
                .update(cx, |state, cx| state.set_value(phase.to_string(), window, cx));
        } else {
            self.ecs_sys_period_input
                .update(cx, |state, cx| state.set_value("30", window, cx));
            self.ecs_sys_phase_input
                .update(cx, |state, cx| state.set_value("0", window, cx));
        }
        let read_val = system.message_read.unwrap_or_default();
        self.ecs_sys_msg_read_select
            .update(cx, |select, cx| select.set_selected_value(&read_val, window, cx));
        let write_val = system.message_write.unwrap_or_default();
        self.ecs_sys_msg_write_select
            .update(cx, |select, cx| select.set_selected_value(&write_val, window, cx));
        self.sync_ecs_route_value_select(window, cx);
    }

    pub fn sync_ecs_route_value_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected_system = self
            .project
            .all_system_catalog()
            .get(self.selected_ecs_system_index)
            .cloned();
        let options = match selected_system {
            Some(sys) if sys.origin == ComponentOrigin::Local => {
                if let Some(event_id) = sys.message_read.as_deref().filter(|s| !s.is_empty())
                    && let Some(event_schema) = crate::ecs_model::find_native_event(event_id)
                    && !event_schema.supported_filters.is_empty()
                {
                    let kind = event_schema
                        .supported_filters
                        .get(self.ecs_sys_route_kind_index)
                        .copied()
                        .unwrap_or(event_schema.supported_filters[0]);
                    let mod_id = &self.project.manifest.id;
                    match kind {
                        crate::ecs_model::EventFilterKind::Block => self
                            .project
                            .blocks
                            .iter()
                            .map(|block| {
                                let qualified = format!("{mod_id}:{}", block.name);
                                SearchableOption::new(qualified.clone(), qualified)
                            })
                            .collect(),
                        crate::ecs_model::EventFilterKind::BlockTag => {
                            let mut tags = std::collections::BTreeSet::new();
                            for block in &self.project.blocks {
                                for tag in &block.tags {
                                    if !tag.trim().is_empty() {
                                        tags.insert(tag.clone());
                                    }
                                }
                            }
                            tags.into_iter()
                                .map(|tag| SearchableOption::new(tag.clone(), format!("#{tag}")))
                                .collect()
                        }
                        crate::ecs_model::EventFilterKind::Structure => {
                            let mut items: Vec<SearchableOption> = self
                                .project
                                .static_structures
                                .iter()
                                .map(|st| {
                                    let q = format!("{mod_id}:{}", st.name);
                                    SearchableOption::new(q.clone(), q)
                                })
                                .collect();
                            items.extend(self.project.procedural_structures.iter().map(|st| {
                                let q = format!("{mod_id}:{}", st.name);
                                SearchableOption::new(q.clone(), q)
                            }));
                            items.extend(self.project.wfc_structures.iter().map(|area| {
                                let q = format!("{mod_id}:{}", area.name);
                                SearchableOption::new(q.clone(), q)
                            }));
                            items
                        }
                        crate::ecs_model::EventFilterKind::StructureTag => {
                            vec![SearchableOption::new("tree".to_string(), "#tree".to_string())]
                        }
                        crate::ecs_model::EventFilterKind::MobSpecies => sorted_mob_keys(&self.project)
                            .into_iter()
                            .map(|key| {
                                let q = format!("{mod_id}:{key}");
                                SearchableOption::new(q.clone(), q)
                            })
                            .collect(),
                        crate::ecs_model::EventFilterKind::MobTag => {
                            vec![
                                SearchableOption::new("herbivore".to_string(), "#herbivore".to_string()),
                                SearchableOption::new("predator".to_string(), "#predator".to_string()),
                                SearchableOption::new("aerial".to_string(), "#aerial".to_string()),
                            ]
                        }
                        crate::ecs_model::EventFilterKind::EntityComponent => self
                            .project
                            .all_component_catalog()
                            .into_iter()
                            .map(|comp| SearchableOption::new(comp.id.clone(), comp.id))
                            .collect(),
                    }
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        let first_value = options.first().map(|opt| opt.value.clone());
        self.ecs_sys_route_value_select.update(cx, |select, cx| {
            select.set_items(SearchableVec::new(options), window, cx);
            if let Some(val) = first_value.as_ref() {
                select.set_selected_value(val, window, cx);
            }
        });
    }

    pub fn set_ecs_system_reactive_only(&mut self, reactive_only: bool, cx: &mut Context<Self>) {
        if let Some(system) = self
            .project
            .ecs_systems
            .get_mut(self.selected_ecs_system_index)
        {
            system.reactive_only = reactive_only;
            self.sync_system_init_registration();
            self.ecs_wasm_stale = true;
            self.mark_project_dirty();
            cx.notify();
        }
    }

    pub fn set_ecs_system_route_kind(
        &mut self,
        kind_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ecs_sys_route_kind_index = kind_index;
        self.sync_ecs_route_value_select(window, cx);
        cx.notify();
    }

    pub fn add_ecs_system_event_filter(
        &mut self,
        kind: crate::ecs_model::EventFilterKind,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return;
        }
        {
            let Some(system) = self
                .project
                .ecs_systems
                .get_mut(self.selected_ecs_system_index)
            else {
                return;
            };
            if let Some(spec) = system.event_filters.iter_mut().find(|f| f.kind == kind) {
                if !spec.values.iter().any(|existing| existing == trimmed) {
                    spec.values.push(trimmed.to_string());
                }
            } else {
                system.event_filters.push(crate::ecs_model::EventFilterSpec {
                    kind,
                    values: vec![trimmed.to_string()],
                });
            }
        }
        self.sync_system_init_registration();
        self.ecs_wasm_stale = true;
        self.mark_project_dirty();
        cx.notify();
    }

    pub fn remove_ecs_system_event_filter_value(
        &mut self,
        kind: crate::ecs_model::EventFilterKind,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        {
            let Some(system) = self
                .project
                .ecs_systems
                .get_mut(self.selected_ecs_system_index)
            else {
                return;
            };
            if let Some(spec) = system.event_filters.iter_mut().find(|f| f.kind == kind) {
                spec.values.retain(|existing| existing != value);
            }
            system.event_filters.retain(|f| !f.values.is_empty());
        }
        self.sync_system_init_registration();
        self.ecs_wasm_stale = true;
        self.mark_project_dirty();
        cx.notify();
    }

    pub(crate) fn sync_system_init_registration(&mut self) {
        if self.has_ecs_sources() && !self.is_ecs_source_unified() {
            self.synchronize_ecs_sources();
        }
    }

    pub fn sync_event_bind_select_for_active_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target_kind = match self.active_tab {
            StudioTab::Blocks => crate::ecs_model::EventFilterKind::Block,
            StudioTab::Structures => crate::ecs_model::EventFilterKind::Structure,
            StudioTab::Mobs => crate::ecs_model::EventFilterKind::MobSpecies,
            _ => {
                self.event_bind_system_select.update(cx, |select, cx| {
                    select.set_items(SearchableVec::new(Vec::new()), window, cx);
                });
                return;
            }
        };
        let options: Vec<SearchableOption> = self
            .project
            .ecs_systems
            .iter()
            .filter(|sys| {
                sys.message_read
                    .as_deref()
                    .and_then(crate::ecs_model::find_native_event)
                    .is_some_and(|ev| ev.supported_filters.contains(&target_kind))
            })
            .map(|sys| SearchableOption::new(sys.id.clone(), sys.id.clone()))
            .collect();
        let first_value = options.first().map(|opt| opt.value.clone());
        self.event_bind_system_select.update(cx, |select, cx| {
            select.set_items(SearchableVec::new(options), window, cx);
            if let Some(val) = first_value.as_ref() {
                select.set_selected_value(val, window, cx);
            }
        });
    }

    pub fn bind_asset_to_ecs_system(
        &mut self,
        system_id: &str,
        kind: crate::ecs_model::EventFilterKind,
        qualified_name: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(system) = self
            .project
            .ecs_systems
            .iter_mut()
            .find(|sys| sys.id == system_id)
        else {
            return;
        };
        if let Some(spec) = system.event_filters.iter_mut().find(|f| f.kind == kind) {
            if !spec.values.iter().any(|v| v == qualified_name) {
                spec.values.push(qualified_name.to_string());
            }
        } else {
            system.event_filters.push(crate::ecs_model::EventFilterSpec {
                kind,
                values: vec![qualified_name.to_string()],
            });
        }
        self.mark_project_dirty();
        self.status_message = format!("'{qualified_name}' vinculado ao sistema '{system_id}'");
        cx.notify();
    }

    pub fn unbind_asset_from_ecs_system(
        &mut self,
        system_id: &str,
        kind: crate::ecs_model::EventFilterKind,
        qualified_name: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(system) = self
            .project
            .ecs_systems
            .iter_mut()
            .find(|sys| sys.id == system_id)
        else {
            return;
        };
        if let Some(spec) = system.event_filters.iter_mut().find(|f| f.kind == kind) {
            spec.values.retain(|v| v != qualified_name);
        }
        system.event_filters.retain(|f| !f.values.is_empty());
        self.mark_project_dirty();
        self.status_message = format!("'{qualified_name}' desvinculado de '{system_id}'");
        cx.notify();
    }

    pub fn create_reactive_system_for_asset(
        &mut self,
        kind: crate::ecs_model::EventFilterKind,
        raw_name: &str,
        qualified_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mod_id = self.project.manifest.id.clone();
        let default_event = match kind {
            crate::ecs_model::EventFilterKind::Structure => "vox:structure_voxel_broken",
            _ => "vox:block_broken",
        };
        let mut stem = format!("{raw_name}_event");
        let mut counter = 2usize;
        while self
            .project
            .ecs_systems
            .iter()
            .any(|sys| sys.id == format!("{mod_id}:{stem}"))
        {
            stem = format!("{raw_name}_event_{counter}");
            counter += 1;
        }
        let mut system = SystemSchemaAsset::default_new(&mod_id, &stem);
        system.stage = SystemStageSpec::PostFixed;
        system.message_read = Some(default_event.to_string());
        system.event_filters = vec![crate::ecs_model::EventFilterSpec {
            kind,
            values: vec![qualified_name.to_string()],
        }];
        system.reactive_only = true;
        let new_id = system.id.clone();
        self.active_tab = StudioTab::Ecs;
        self.ecs_sub_mode = 1;
        self.add_ecs_system(system, window, cx);
        self.status_message = format!("Sistema reativo '{new_id}' criado");
        cx.notify();
    }

    pub fn open_ecs_system_by_id(
        &mut self,
        system_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let catalog = self.project.all_system_catalog();
        if let Some(index) = catalog.iter().position(|sys| sys.id == system_id) {
            self.active_tab = StudioTab::Ecs;
            self.ecs_sub_mode = 1;
            self.selected_ecs_system_index = index;
            self.ecs_sys_route_kind_index = 0;
            self.sync_ecs_system_inputs(window, cx);
            self.sync_ecs_unified_editor(window, cx);
            cx.notify();
        }
    }

    pub fn apply_ecs_editor_text_change(&mut self, edited_text: String) {
        let Some(name) = self.ecs_active_source.clone() else {
            return;
        };
        let mut files = ecs_module_sources(&self.project);
        files.insert(name, edited_text);
        self.store_ecs_sources(files);
    }

    pub fn sync_ecs_unified_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !ecs_module_sources(&self.project).contains_key(&self.selected_ecs_source) {
            self.selected_ecs_source = self.project.manifest.id.clone();
        }
        self.ecs_active_source = self.active_ecs_source_name();
        let text = self
            .ecs_active_source
            .as_ref()
            .and_then(|name| ecs_module_sources(&self.project).remove(name))
            .unwrap_or_default();
        self.suppress_ecs_code_sync = true;
        self.ecs_unified_code_editor.update(cx, |editor, cx| {
            editor.set_value(text, window, cx);
        });
        self.suppress_ecs_code_sync = false;
        let shared_name = self
            .selected_ecs_source
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string();
        self.ecs_source_name_input
            .update(cx, |state, cx| state.set_value(shared_name, window, cx));
    }

    pub fn create_new_ecs_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mod_id = self.project.manifest.id.clone();
        let id = self
            .unused_ecs_system_id(&format!("sistema_{}", self.project.ecs_systems.len() + 1));
        let stem = id.rsplit(':').next().unwrap_or(&id).to_string();
        self.status_message = format!("Sistema '{id}' criado");
        self.add_ecs_system(SystemSchemaAsset::default_new(&mod_id, &stem), window, cx);
        cx.notify();
    }

    pub fn cycle_ecs_system_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(system) = self
            .project
            .ecs_systems
            .get_mut(self.selected_ecs_system_index)
        else {
            return;
        };
        system.stage = match system.stage {
            SystemStageSpec::FixedEveryTick => SystemStageSpec::FixedFast,
            SystemStageSpec::FixedFast => SystemStageSpec::FixedMedium,
            SystemStageSpec::FixedMedium => SystemStageSpec::FixedSlow,
            SystemStageSpec::FixedSlow => SystemStageSpec::FixedVerySlow,
            SystemStageSpec::FixedVerySlow => SystemStageSpec::FixedCustomInterval {
                period: 30,
                phase: 0,
            },
            SystemStageSpec::FixedCustomInterval { .. } => SystemStageSpec::PostFixed,
            SystemStageSpec::PostFixed => SystemStageSpec::FixedEveryTick,
        };
        self.sync_system_init_registration();
        self.mark_project_dirty();
        self.sync_ecs_system_inputs(window, cx);
        cx.notify();
    }

    pub fn set_ecs_system_include_entity_id(&mut self, include: bool, cx: &mut Context<Self>) {
        if let Some(system) = self
            .project
            .ecs_systems
            .get_mut(self.selected_ecs_system_index)
        {
            system.include_entity_id = include;
            self.mark_project_dirty();
            cx.notify();
        }
    }

    pub fn add_column_to_selected_ecs_system(
        &mut self,
        component_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(system) = self
            .project
            .ecs_systems
            .get_mut(self.selected_ecs_system_index)
        else {
            return;
        };
        let binding = component_id
            .split(':')
            .next_back()
            .unwrap_or("item")
            .to_string();
        system.query.push(QueryColumnSpec {
            component: component_id.to_string(),
            access: QueryAccessMode::Read,
            binding,
        });
        self.mark_project_dirty();
        cx.notify();
    }

    pub fn set_ecs_system_column_access(
        &mut self,
        col_index: usize,
        access: QueryAccessMode,
        cx: &mut Context<Self>,
    ) {
        if let Some(system) = self
            .project
            .ecs_systems
            .get_mut(self.selected_ecs_system_index)
            && let Some(col) = system.query.get_mut(col_index)
        {
            col.access = access;
            self.mark_project_dirty();
            cx.notify();
        }
    }

    pub fn remove_ecs_system_column(&mut self, col_index: usize, cx: &mut Context<Self>) {
        if let Some(system) = self
            .project
            .ecs_systems
            .get_mut(self.selected_ecs_system_index)
            && col_index < system.query.len()
        {
            system.query.remove(col_index);
            self.mark_project_dirty();
            cx.notify();
        }
    }

    pub fn sync_ecs_components_to_code_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_ecs_source_unified() {
            self.split_ecs_sources();
        }
        if !self.is_ecs_source_unified() && self.update_ecs_sources(refresh_component_sources) {
            self.mark_project_dirty();
            self.ecs_last_compile_log =
                "Componentes atualizados em ecs/components/ a partir das propriedades.".to_string();
            self.status_message = "Componentes atualizados em ecs/components/".to_string();
        }
        self.sync_ecs_unified_editor(window, cx);
        cx.notify();
    }

    pub(crate) fn refresh_selected_ecs_signature(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(system) = self.selected_ecs_system() else {
            return;
        };
        let name = system_module_name(&system);
        let updated = self.update_ecs_sources(|files, context| {
            let mut files = files.clone();
            let source = match files.get(&name) {
                Some(source) => refresh_system_source(source, &system, context)?,
                None => create_system_source(&system, context)?,
            };
            files.insert(name.clone(), source);
            synchronize_sources(&files, context)
        });
        if updated {
            self.mark_project_dirty();
            self.status_message = format!("Assinatura atualizada em ecs/{name}.rs");
        }
        self.sync_ecs_unified_editor(window, cx);
        cx.notify();
    }

    pub fn compile_unified_ecs_wasm_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mod_id = self.project.manifest.id.clone();
        let conflicts = self.pull_external_ecs_edits();
        if !conflicts.is_empty() {
            self.ecs_last_compile_log = format!(
                "Estes arquivos mudaram no disco e também aqui no Studio:\n{}\nSalve o mod para ficar com a versão do Studio, ou use \"Recarregar do disco\" para ficar com a do disco, e compile de novo.",
                conflicts
                    .iter()
                    .map(|name| format!("  ecs/{name}.rs"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            self.status_message = "Compilação parada: arquivos mudaram no disco".to_string();
            cx.notify();
            return;
        }
        if self.has_ecs_sources()
            && !self.is_ecs_source_unified()
            && !self.synchronize_ecs_sources()
        {
            cx.notify();
            return;
        }
        self.sync_ecs_unified_editor(window, cx);
        let sources = ecs_module_sources(&self.project);
        if !sources.contains_key(&mod_id) {
            self.ecs_last_compile_log =
                "Crie um sistema ou componente antes de compilar para WASM.".to_string();
            self.status_message = "Código ECS vazio".to_string();
            cx.notify();
            return;
        }
        self.ecs_compiling = true;
        let work_root = resolve_work_root(&self.project);
        let result = compile_unified_mod_ecs_to_wasm(&work_root, &mod_id, &sources);
        self.record_ecs_sources_written();
        self.ecs_compiling = false;
        self.ecs_last_compile_log = result.log.clone();
        if result.success
            && let Some(bytes) = result.wasm_bytes
        {
            if let Some(script) = self
                .project
                .ecs_scripts
                .iter_mut()
                .find(|s| s.name == mod_id && s.language == ScriptLanguage::Rust)
            {
                script.wasm_bytes = Some(bytes);
                script.last_compile_log = result.log;
                script.last_compile_ok = Some(true);
            }
            self.ecs_wasm_stale = false;
            self.mark_project_dirty();
            self.status_message = format!("ecs/{mod_id}.wasm compilado com sucesso");
        } else {
            self.status_message = format!("Falha ao compilar ecs/{mod_id}.wasm");
        }
        cx.notify();
    }

    pub fn open_unified_ecs_in_vscode(&mut self, cx: &mut Context<Self>) {
        let name = self
            .active_ecs_source_name()
            .unwrap_or_else(|| self.project.manifest.id.clone());
        let conflicts = self.pull_external_ecs_edits();
        if !conflicts.is_empty() {
            self.status_message = format!(
                "Arquivos mudaram no disco e no Studio ({}); salve ou recarregue antes de abrir",
                conflicts.join(", ")
            );
            cx.notify();
            return;
        }
        let rel = format!("ecs/{name}.rs");
        match prepare_language_project(&self.project, IdeLanguageProject::Rust, Some(&rel)) {
            Ok(prepared) => {
                self.record_ecs_sources_written();
                self.last_ide_work_root = Some(prepared.work_root.clone());
                self.last_ide_project_path = Some(prepared.project_dir.clone());
                match open_in_vscode(&prepared) {
                    Ok(msg) => self.status_message = msg,
                    Err(err) => self.status_message = err,
                }
            }
            Err(err) => self.status_message = err,
        }
        cx.notify();
    }

    pub fn reload_unified_ecs_from_disk(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work_root = resolve_work_root(&self.project);
        let mut files = ecs_module_sources(&self.project);
        let updated = self.ecs_ledger.take_disk_version(&work_root, &mut files);
        let disk_root: EcsSourceFiles = files
            .iter()
            .filter(|(name, _)| **name == self.project.manifest.id)
            .map(|(name, source)| (name.clone(), source.clone()))
            .collect();
        let is_disk_unified = is_unified_source(
            &disk_root,
            &ecs_context(&self.project, &native_component_catalog()),
        );
        if is_disk_unified {
            files = disk_root;
        }
        self.status_message = if updated.is_empty() {
            "O código ECS já está igual ao disco".to_string()
        } else {
            self.store_ecs_sources(files);
            self.mark_project_dirty();
            format!("{} arquivos ECS recarregados do disco", updated.len())
        };
        if is_disk_unified {
            self.split_ecs_sources();
        }
        self.sync_ecs_unified_editor(window, cx);
        cx.notify();
    }
}

pub(crate) fn format_field_value_for_input(kind: ComponentFieldKind, value: &Value) -> String {
    match kind {
        ComponentFieldKind::Vec2F32
        | ComponentFieldKind::Vec3F32
        | ComponentFieldKind::Vec4F32
        | ComponentFieldKind::ColorRgb => value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| item.as_f64().unwrap_or(0.0).to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default(),
        ComponentFieldKind::Vec3I32 => value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| item.as_i64().unwrap_or(0).to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default(),
        ComponentFieldKind::Bool => value
            .as_bool()
            .unwrap_or_else(|| value.as_u64().is_some_and(|number| number != 0))
            .to_string(),
        ComponentFieldKind::BlockRef
        | ComponentFieldKind::StructureRef
        | ComponentFieldKind::MobSpeciesRef
        | ComponentFieldKind::BlockTagRef
        | ComponentFieldKind::MobTagRef
        | ComponentFieldKind::StructureTagRef => value.as_str().unwrap_or_default().to_string(),
        ComponentFieldKind::Enum => {
            if let Some(text) = value.as_str() {
                text.to_string()
            } else {
                value.to_string()
            }
        }
        _ => value.to_string(),
    }
}

pub(crate) fn parse_field_value_from_input(kind: ComponentFieldKind, raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    match kind {
        ComponentFieldKind::F32 | ComponentFieldKind::F64 => {
            trimmed.parse::<f64>().ok().map(|number| json!(number))
        }
        ComponentFieldKind::I32
        | ComponentFieldKind::I64
        | ComponentFieldKind::I16
        | ComponentFieldKind::I8 => trimmed.parse::<i64>().ok().map(|number| json!(number)),
        ComponentFieldKind::U32
        | ComponentFieldKind::U64
        | ComponentFieldKind::U16
        | ComponentFieldKind::U8 => trimmed.parse::<u64>().ok().map(|number| json!(number)),
        ComponentFieldKind::Bool => match trimmed.to_ascii_lowercase().as_str() {
            "true" | "1" | "sim" => Some(json!(true)),
            "false" | "0" | "nao" | "não" => Some(json!(false)),
            _ => None,
        },
        ComponentFieldKind::Vec2F32 => parse_float_array(trimmed, 2),
        ComponentFieldKind::Vec3F32 | ComponentFieldKind::ColorRgb => parse_float_array(trimmed, 3),
        ComponentFieldKind::Vec4F32 => parse_float_array(trimmed, 4),
        ComponentFieldKind::Vec3I32 => {
            let values: Result<Vec<i64>, _> = trimmed
                .split(',')
                .map(|part| part.trim().parse::<i64>())
                .collect();
            let list = values.ok()?;
            if list.len() == 3 {
                Some(json!(list))
            } else {
                None
            }
        }
        ComponentFieldKind::BlockRef
        | ComponentFieldKind::StructureRef
        | ComponentFieldKind::MobSpeciesRef
        | ComponentFieldKind::BlockTagRef
        | ComponentFieldKind::MobTagRef
        | ComponentFieldKind::StructureTagRef => Some(json!(trimmed)),
        ComponentFieldKind::Enum => {
            if let Ok(number) = trimmed.parse::<u64>() {
                Some(json!(number))
            } else {
                Some(json!(trimmed))
            }
        }
    }
}

fn parse_float_array(trimmed: &str, expected_len: usize) -> Option<Value> {
    let values: Result<Vec<f64>, _> = trimmed
        .split(',')
        .map(|part| part.trim().parse::<f64>())
        .collect();
    let list = values.ok()?;
    if list.len() == expected_len {
        Some(json!(list))
    } else {
        None
    }
}

fn read_project_target_components(
    project: &ModProject,
    target: &AttachmentTarget,
) -> BTreeMap<String, Value> {
    match target {
        AttachmentTarget::Block(idx) => project
            .blocks
            .get(*idx)
            .map(|block| block.custom_components.clone())
            .unwrap_or_default(),
        AttachmentTarget::StaticStructure(idx) => project
            .static_structures
            .get(*idx)
            .map(|structure| structure.custom_components.clone())
            .unwrap_or_default(),
        AttachmentTarget::ProceduralStructure(idx) => project
            .procedural_structures
            .get(*idx)
            .map(|structure| structure.custom_components.clone())
            .unwrap_or_default(),
        AttachmentTarget::Mob(name) => project
            .mob_definitions
            .get(name)
            .map(|raw| parse_mob_custom_components(raw))
            .unwrap_or_default(),
    }
}

fn mutate_project_target_components(
    project: &mut ModProject,
    target: &AttachmentTarget,
    mutator: impl FnOnce(&mut BTreeMap<String, Value>),
) {
    match target {
        AttachmentTarget::Block(idx) => {
            if let Some(block) = project.blocks.get_mut(*idx) {
                mutator(&mut block.custom_components);
            }
        }
        AttachmentTarget::StaticStructure(idx) => {
            if let Some(structure) = project.static_structures.get_mut(*idx) {
                mutator(&mut structure.custom_components);
            }
        }
        AttachmentTarget::ProceduralStructure(idx) => {
            if let Some(structure) = project.procedural_structures.get_mut(*idx) {
                mutator(&mut structure.custom_components);
            }
        }
        AttachmentTarget::Mob(name) => {
            let raw = project
                .mob_definitions
                .get(name)
                .cloned()
                .unwrap_or_else(|| "{}".to_string());
            let mut map = parse_mob_custom_components(&raw);
            mutator(&mut map);
            let updated = write_mob_custom_components(&raw, &map);
            project.mob_definitions.insert(name.clone(), updated);
        }
    }
}

pub(crate) fn replaced_on_disk_note(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    format!(
        "; a versão do Studio substituiu a do disco em: {}",
        names.join(", ")
    )
}

fn remove_unchanged_schema<Schema>(path: &Path, saved: &Schema)
where
    Schema: Serialize + DeserializeOwned,
{
    let is_unchanged = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Schema>(&bytes).ok())
        .is_some_and(|on_disk| serde_json::to_value(on_disk).ok() == serde_json::to_value(saved).ok());
    if is_unchanged {
        let _ = std::fs::remove_file(path);
    }
}

fn ecs_context<'a>(
    project: &'a ModProject,
    native_catalog: &'a [ComponentSchemaAsset],
) -> EcsSourceContext<'a> {
    EcsSourceContext {
        mod_id: &project.manifest.id,
        components: &project.ecs_components,
        systems: &project.ecs_systems,
        native_catalog,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_components_attach_override_and_reset_for_block_structure_and_mob() {
        let mut project = ModProject::new_starter();
        let mut schema = ComponentSchemaAsset::default_new("starter", "heat");
        schema.fields.push(ComponentFieldSpec {
            name: "temperature".to_string(),
            kind: ComponentFieldKind::F32,
            default: json!(25.0),
            enum_variants: Vec::new(),
            min: None,
            max: None,
            step: None,
            tooltip: None,
        });
        project.ecs_components.push(schema.clone());
        project
            .mob_definitions
            .insert("slime".to_string(), "{\"rig\":\"slime\"}".to_string());

        let targets = [
            AttachmentTarget::Block(0),
            AttachmentTarget::StaticStructure(0),
            AttachmentTarget::Mob("slime".to_string()),
        ];

        for target in targets {
            mutate_project_target_components(&mut project, &target, |map| {
                map.insert(schema.id.clone(), schema.default_object_value());
            });
            let after_attach = read_project_target_components(&project, &target);
            assert_eq!(after_attach[&schema.id]["temperature"], json!(25.0));

            mutate_project_target_components(&mut project, &target, |map| {
                if let Some(obj) = map.get_mut(&schema.id).and_then(Value::as_object_mut) {
                    obj.insert("temperature".to_string(), json!(99.5));
                }
            });
            let after_override = read_project_target_components(&project, &target);
            assert_eq!(after_override[&schema.id]["temperature"], json!(99.5));

            mutate_project_target_components(&mut project, &target, |map| {
                map.insert(schema.id.clone(), schema.default_object_value());
            });
            let after_reset = read_project_target_components(&project, &target);
            assert_eq!(after_reset[&schema.id]["temperature"], json!(25.0));
        }
    }

    #[test]
    fn field_value_format_and_parse_roundtrip() {
        let vec3 = json!([1.5, 2.0, 3.25]);
        let formatted = format_field_value_for_input(ComponentFieldKind::Vec3F32, &vec3);
        assert_eq!(
            parse_field_value_from_input(ComponentFieldKind::Vec3F32, &formatted),
            Some(vec3)
        );
        assert_eq!(
            parse_field_value_from_input(ComponentFieldKind::Bool, "sim"),
            Some(json!(true))
        );
        assert_eq!(
            parse_field_value_from_input(ComponentFieldKind::BlockRef, "core:pedra"),
            Some(json!("core:pedra"))
        );
    }
}
