use std::collections::BTreeSet;
use std::path::PathBuf;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::*;
use vox_desktop_ui::controls::{
    ListPanelRow, SearchableOption, create_searchable_select, render_list_panel,
    render_workspace_toolbar, sync_searchable_select,
};
use vox_desktop_ui::theme::{
    CONTROL_HEIGHT, LIST_ROW_HEIGHT, RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, SPACE_4,
    studio_border, studio_danger, studio_field, studio_muted, studio_raised, studio_text,
};
use vox_launcher_core::{ContentGroup, ImportOutcome, InstalledMod, StudioRequest, import_mod};
use vox_vpack::vmod::VmodEntryKind;

use crate::app::{
    LauncherApp, Screen, TEXT_SMALL, counted, render_note, render_property, render_section_title,
};
use crate::dialogs::Modal;
use crate::profiles_screen::{filter_text, render_empty_workspace};
use crate::textures::{ModContent, load_mod_content};

const CONTENT_SEARCH_WIDTH: f32 = 260.0;
const TEXTURE_CELL_WIDTH: f32 = 80.0;
const TEXTURE_SIDE: f32 = 40.0;
const VERSION_SELECT_WIDTH: f32 = 140.0;
const MONOSPACE_FONT: &str = "JetBrains Mono";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModSelection {
    Installed { id: String, version: String },
    Unreadable(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ContentSource {
    path: PathBuf,
    payload_checksum: u32,
    file_size: u64,
}

pub(crate) struct ModsState {
    pub(crate) selection: Option<ModSelection>,
    content: Option<ModContent>,
    content_error: Option<String>,
    source: Option<ContentSource>,
    generation: u64,
    collapsed: BTreeSet<&'static str>,
    version_select: Entity<SelectState<SearchableVec<SearchableOption>>>,
    version_options: (Vec<String>, String),
    _subscription: Subscription,
}

struct ModEntry {
    selection: ModSelection,
    label: String,
}

impl ModsState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<LauncherApp>) -> Self {
        let version_select = create_searchable_select(Vec::new(), None, window, cx);
        let subscription = cx.subscribe_in(
            &version_select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<SearchableOption>>, window, cx| {
                let SelectEvent::Confirm(value) = event;
                let id = selected_identifier(this.mods.selection.as_ref()).map(str::to_string);
                if let (Some(id), Some(version)) = (id, value.clone()) {
                    this.select_mod(ModSelection::Installed { id, version }, window, cx);
                }
            },
        );
        Self {
            selection: None,
            content: None,
            content_error: None,
            source: None,
            generation: 0,
            collapsed: BTreeSet::from(["Manifestos"]),
            version_select,
            version_options: (Vec::new(), String::new()),
            _subscription: subscription,
        }
    }
}

impl LauncherApp {
    pub(crate) fn mods_context(&self) -> String {
        format!(
            "{} · {}",
            counted(
                self.library.identifiers().len(),
                "mod instalado",
                "mods instalados",
            ),
            counted(
                self.library.unreadable.len(),
                "arquivo ilegível",
                "arquivos ilegíveis",
            )
        )
    }

    pub(crate) fn refresh_mod_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selection = match self.mods.selection.clone() {
            Some(ModSelection::Installed { id, version })
                if self.library.find(&id, &version).is_some() =>
            {
                Some(ModSelection::Installed { id, version })
            }
            Some(ModSelection::Installed { id, .. }) => self
                .library
                .latest(&id)
                .map(installed_selection)
                .or_else(|| self.first_mod_selection()),
            Some(ModSelection::Unreadable(path))
                if self
                    .library
                    .unreadable
                    .iter()
                    .any(|unreadable| unreadable.path == path) =>
            {
                Some(ModSelection::Unreadable(path))
            }
            _ => self.first_mod_selection(),
        };
        self.mods.selection = selection;
        self.sync_mod_version_select(window, cx);
        self.load_selected_content(window, cx);
    }

    pub(crate) fn choose_mod_to_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.building.is_some() {
            self.report_error("Aguarde a montagem terminar para importar mods.");
            cx.notify();
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().add_filter("Vox Mod", &["vmod"]);
            if let Some(handle) = dialog.pick_file().await {
                let source = handle.path().to_path_buf();
                let _ = this.update_in(cx, |this, window, cx| {
                    this.import_mod_file(source, false, window, cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn import_mod_file(
        &mut self,
        source: PathBuf,
        replace_existing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.building.is_some() {
            self.report_error("Aguarde a montagem terminar para importar mods.");
            cx.notify();
            return;
        }
        let paths = self.paths.clone();
        let import_source = source.clone();
        let task = cx.background_executor().spawn(async move {
            import_mod(&paths, &import_source, replace_existing).map_err(|error| error.to_string())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(ImportOutcome::Installed(key)) => {
                        this.build_errors.clear();
                        this.report_info(format!("Importado: {} {}.", key.id, key.version));
                        this.mods.selection = Some(ModSelection::Installed {
                            id: key.id,
                            version: key.version,
                        });
                        this.reload(window, cx);
                    }
                    Ok(ImportOutcome::AlreadyInstalled(key)) => {
                        this.report_info(format!("{} {} já está instalado.", key.id, key.version));
                    }
                    Ok(ImportOutcome::NeedsConfirmation { key, .. }) => {
                        this.profile_menu = None;
                        this.modal = Some(Modal::ReplaceMod { source, key });
                    }
                    Err(error) => this.report_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn profiles_using(&self, id: &str, version: &str) -> Vec<String> {
        self.store
            .profiles()
            .iter()
            .filter(|stored| {
                stored
                    .profile
                    .mods
                    .iter()
                    .any(|entry| entry.enabled && entry.id == id && entry.version == version)
            })
            .map(|stored| stored.profile.name.clone())
            .collect()
    }

    pub(crate) fn render_mod_navigation(&self, cx: &mut Context<Self>) -> AnyElement {
        let filter = filter_text(&self.mod_filter, cx);
        let entries = self.mod_entries();
        let count = entries.len();
        let selected_id = selected_identifier(self.mods.selection.as_ref());
        let rows: Vec<ListPanelRow> = entries
            .into_iter()
            .enumerate()
            .filter(|(_, entry)| entry.label.to_lowercase().contains(&filter))
            .map(|(index, entry)| {
                let (selected, swatch) = match &entry.selection {
                    ModSelection::Installed { id, .. } => (selected_id == Some(id.as_str()), None),
                    ModSelection::Unreadable(_) => (
                        self.mods.selection.as_ref() == Some(&entry.selection),
                        Some(studio_danger()),
                    ),
                };
                ListPanelRow {
                    index,
                    label: entry.label,
                    badge: None,
                    thumbnail: None,
                    swatch,
                    selected,
                }
            })
            .collect();
        let has_filter = !filter.is_empty();
        let empty_message = if has_filter {
            "Nenhum mod corresponde. Limpar filtro."
        } else {
            "Nenhum mod instalado. Importe um .vmod."
        };
        let panel = render_list_panel(
            "mods",
            "Mods",
            count,
            "Importar .vmod…",
            &self.mod_filter,
            empty_message,
            rows,
            has_filter,
            |this: &mut Self, window, cx| this.choose_mod_to_import(window, cx),
            |this: &mut Self, index, window, cx| {
                if let Some(entry) = this.mod_entries().into_iter().nth(index) {
                    this.select_mod(entry.selection, window, cx);
                }
            },
            |_: &mut Self, _, _, _, _| {},
            cx,
        )
        .into_any_element();

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(div().flex_1().min_h_0().child(panel))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .p(px(SPACE_2))
                    .gap(px(SPACE_2))
                    .child(
                        Button::new("mods-import")
                            .label("Importar…")
                            .h(px(CONTROL_HEIGHT))
                            .flex_1()
                            .disabled(self.building.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_mod_to_import(window, cx);
                            })),
                    )
                    .child(
                        Button::new("mods-refresh")
                            .label("Atualizar")
                            .h(px(CONTROL_HEIGHT))
                            .flex_1()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.mods.source = None;
                                this.reload(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_mod_workspace(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(ModSelection::Unreadable(path)) = &self.mods.selection {
            let reason = self
                .library
                .unreadable
                .iter()
                .find(|unreadable| &unreadable.path == path)
                .map(|unreadable| unreadable.reason.clone())
                .unwrap_or_default();
            return render_empty_workspace(format!("{}: {reason}", path.display()));
        }
        if self.mods.selection.is_none() {
            return render_empty_workspace("Importe ou crie um mod para começar.");
        }
        if let Some(error) = &self.mods.content_error {
            return render_empty_workspace(error.clone());
        }
        let Some(content) = &self.mods.content else {
            return render_empty_workspace("Lendo o conteúdo do mod…");
        };
        let toolbar = render_workspace_toolbar(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .items_center()
                .justify_between()
                .gap(px(SPACE_2))
                .child(render_section_title("Conteúdo"))
                .child(
                    div()
                        .w(px(CONTENT_SEARCH_WIDTH))
                        .h(px(CONTROL_HEIGHT))
                        .bg(studio_field())
                        .rounded(px(RADIUS_CONTROL))
                        .child(Input::new(&self.content_filter)),
                ),
        )
        .into_any_element();
        let filter = filter_text(&self.content_filter, cx);
        let mut groups = div()
            .id("mod-content")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(SPACE_4))
            .gap(px(SPACE_3));
        for group in &content.inspection.groups {
            groups = groups.child(self.render_content_group(content, group, &filter, cx));
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(toolbar)
            .child(groups)
            .into_any_element()
    }

    pub(crate) fn render_mod_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let installed = match &self.mods.selection {
            Some(ModSelection::Installed { id, version }) => self.library.find(id, version),
            _ => None,
        };
        let Some(installed) = installed else {
            return render_note("Nenhum mod selecionado.", studio_muted());
        };
        let dependencies = if installed.dependencies.is_empty() {
            "nenhuma".to_string()
        } else {
            installed.dependencies.join(", ")
        };
        let users = self.profiles_using(&installed.key.id, &installed.key.version);
        let users = if users.is_empty() {
            "nenhum perfil".to_string()
        } else {
            users.join(", ")
        };
        let versions: Vec<&str> = self
            .library
            .versions(&installed.key.id)
            .iter()
            .map(|version| version.key.version.as_str())
            .collect();
        let studio_path = installed.path.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE_3))
            .child(render_section_title(installed.name.clone()))
            .child(render_property(
                "Id",
                installed.key.id.clone(),
                studio_text(),
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(SPACE_2))
                    .child(div().text_color(studio_muted()).child("Versão"))
                    .child(div().w(px(VERSION_SELECT_WIDTH)).child(
                        Select::new(&self.mods.version_select).search_placeholder("Pesquisar…"),
                    )),
            )
            .child(render_property("Dependências", dependencies, studio_text()))
            .child(render_property("Usado em", users, studio_text()))
            .child(render_property(
                "Instaladas",
                versions.join(", "),
                studio_text(),
            ))
            .child(render_property(
                "Tamanho",
                format!("{} KB", installed.file_size.div_ceil(1024)),
                studio_text(),
            ))
            .child(
                Button::new("mod-add-to-profile")
                    .label("Adicionar a um perfil…")
                    .h(px(CONTROL_HEIGHT))
                    .w_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_add_to_profile();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("mod-open-studio")
                    .label("Abrir no Mod Studio")
                    .h(px(CONTROL_HEIGHT))
                    .w_full()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_studio(StudioRequest::Open(studio_path.clone()));
                        cx.notify();
                    })),
            )
            .child(
                Button::new("mod-remove")
                    .label("Remover esta versão")
                    .h(px(CONTROL_HEIGHT))
                    .w_full()
                    .text_color(studio_danger())
                    .disabled(self.building.is_some())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_remove_mod();
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn select_mod(&mut self, selection: ModSelection, window: &mut Window, cx: &mut Context<Self>) {
        self.mods.selection = Some(selection);
        self.sync_mod_version_select(window, cx);
        self.load_selected_content(window, cx);
        cx.notify();
    }

    fn mod_entries(&self) -> Vec<ModEntry> {
        let installed = self
            .library
            .identifiers()
            .into_iter()
            .filter_map(|id| self.library.latest(id))
            .map(|latest| ModEntry {
                selection: installed_selection(latest),
                label: latest.name.clone(),
            });
        let unreadable = self.library.unreadable.iter().map(|unreadable| {
            let file_name = unreadable
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            ModEntry {
                selection: ModSelection::Unreadable(unreadable.path.clone()),
                label: format!("{file_name} · ilegível"),
            }
        });
        installed.chain(unreadable).collect()
    }

    fn first_mod_selection(&self) -> Option<ModSelection> {
        self.mod_entries()
            .into_iter()
            .next()
            .map(|entry| entry.selection)
    }

    fn sync_mod_version_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options: (Vec<String>, String) = match &self.mods.selection {
            Some(ModSelection::Installed { id, version }) => (
                self.library
                    .versions(id)
                    .iter()
                    .map(|installed| installed.key.version.clone())
                    .collect(),
                version.clone(),
            ),
            _ => (Vec::new(), String::new()),
        };
        if options == self.mods.version_options {
            return;
        }
        let items = options
            .0
            .iter()
            .map(|version| SearchableOption::new(version.clone(), version.clone()))
            .collect();
        sync_searchable_select(
            &self.mods.version_select,
            Some(items),
            Some(&options.1),
            window,
            cx,
        );
        self.mods.version_options = options;
    }

    fn load_selected_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen != Screen::Mods {
            return;
        }
        let source = match &self.mods.selection {
            Some(ModSelection::Installed { id, version }) => {
                self.library
                    .find(id, version)
                    .map(|installed| ContentSource {
                        path: installed.path.clone(),
                        payload_checksum: installed.payload_checksum,
                        file_size: installed.file_size,
                    })
            }
            _ => None,
        };
        if source == self.mods.source {
            return;
        }
        self.release_content(window);
        self.mods.source = source.clone();
        self.mods.content_error = None;
        self.mods.generation += 1;
        let Some(source) = source else {
            return;
        };
        let generation = self.mods.generation;
        let task = cx
            .background_executor()
            .spawn(async move { load_mod_content(&source.path) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.mods.generation != generation {
                    return;
                }
                match result {
                    Ok(content) => this.mods.content = Some(content),
                    Err(error) => this.mods.content_error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn release_content(&mut self, window: &mut Window) {
        let Some(content) = self.mods.content.take() else {
            return;
        };
        for image in content.thumbnails.into_values() {
            if let Err(error) = window.drop_image(image) {
                tracing::warn!("falha ao liberar miniatura: {error}");
            }
        }
    }

    fn render_content_group(
        &self,
        content: &ModContent,
        group: &ContentGroup,
        filter: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = group.label;
        let matching: Vec<_> = group
            .entries
            .iter()
            .filter(|entry| entry.path.to_lowercase().contains(filter))
            .collect();
        let collapsed = self.mods.collapsed.contains(label);
        let arrow = if collapsed { "▸" } else { "▾" };
        let header = div()
            .id(SharedString::from(format!("content-group-{label}")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(SPACE_2))
            .h(px(CONTROL_HEIGHT))
            .cursor_pointer()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{arrow} {label}")),
            )
            .child(
                div()
                    .text_size(px(TEXT_SMALL))
                    .text_color(studio_muted())
                    .child(matching.len().to_string()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.mods.collapsed.remove(label) {
                    this.mods.collapsed.insert(label);
                }
                cx.notify();
            }));
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_2))
            .pb(px(SPACE_2))
            .border_b_1()
            .border_color(studio_border())
            .child(header);
        if collapsed {
            return section.into_any_element();
        }
        if group.kind == VmodEntryKind::TexturePng {
            let mut grid = div().flex().flex_row().flex_wrap().gap(px(SPACE_2));
            for entry in matching {
                let preview = match content.thumbnails.get(&entry.path) {
                    Some(image) => img(image.clone())
                        .w(px(TEXTURE_SIDE))
                        .h(px(TEXTURE_SIDE))
                        .into_any_element(),
                    None => div()
                        .w(px(TEXTURE_SIDE))
                        .h(px(TEXTURE_SIDE))
                        .border_1()
                        .border_color(studio_danger())
                        .into_any_element(),
                };
                grid = grid.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(SPACE_1))
                        .py(px(SPACE_2))
                        .w(px(TEXTURE_CELL_WIDTH))
                        .rounded(px(RADIUS_CONTROL))
                        .bg(studio_raised())
                        .child(preview)
                        .child(
                            div()
                                .w_full()
                                .px(px(SPACE_1))
                                .truncate()
                                .text_size(px(TEXT_SMALL))
                                .child(entry.name.clone()),
                        ),
                );
            }
            section = section.child(grid);
        } else if group.kind == VmodEntryKind::Manifest {
            let mut text = div()
                .flex()
                .flex_col()
                .p(px(SPACE_2))
                .rounded(px(RADIUS_CONTROL))
                .bg(studio_field())
                .font_family(MONOSPACE_FONT);
            for line in content.inspection.manifest_text.lines() {
                text = text.child(div().child(line.to_string()));
            }
            section = section.child(text);
        } else {
            for entry in matching {
                section = section.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(SPACE_2))
                        .h(px(LIST_ROW_HEIGHT))
                        .px(px(SPACE_2))
                        .child(div().truncate().child(entry.name.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(TEXT_SMALL))
                                .text_color(studio_muted())
                                .child(entry.path.clone()),
                        ),
                );
            }
        }
        section.into_any_element()
    }
}

fn installed_selection(installed: &InstalledMod) -> ModSelection {
    ModSelection::Installed {
        id: installed.key.id.clone(),
        version: installed.key.version.clone(),
    }
}

fn selected_identifier(selection: Option<&ModSelection>) -> Option<&str> {
    match selection {
        Some(ModSelection::Installed { id, .. }) => Some(id),
        _ => None,
    }
}
