use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;

use crate::disk_index::DiskCategory;
use crate::item_folders::{FolderCollection, ItemFolders, collection_item_names};
use crate::ui::app_shell_vegetation::VegetationInput;
use crate::ui::app_shell::{
    ActivePopover, ListCollectionKind, ListContextMenu, StudioTab, VoxModStudioApp,
};
use crate::ui::controls::{
    ListPanelEntry, ListPanelFolder, ListPanelFolderActions, ListPanelRow,
};
use crate::ui::theme::{
    CONTROL_HEIGHT, RADIUS_PANEL, SPACE_1, SPACE_2, studio_border, studio_danger, studio_muted,
    studio_surface, studio_text,
};

const FOLDER_POPOVER_WIDTH: f32 = 240.0;
const FOLDER_CHOICES_MAX_HEIGHT: f32 = 240.0;
const FOLDER_POPOVER_MAX_HEIGHT: f32 = 340.0;

#[derive(Clone, Debug)]
pub(crate) enum FolderNamePurpose {
    Create { moved_items: Vec<String> },
    Rename { folder: String },
}

pub(crate) struct ItemRenameOrigin {
    collection: FolderCollection,
    index: usize,
    folder: Option<String>,
}

impl VoxModStudioApp {
    pub(crate) fn follow_item_rename(
        &mut self,
        collection: FolderCollection,
        index: usize,
        old_name: &str,
        new_name: &str,
    ) {
        self.project
            .disk_index
            .rename(disk_category_of(collection), index, old_name, new_name);
        let item_names = collection_item_names(&self.project, collection);
        let folders = self.project.folders.collection_mut(collection);
        let origin = match self.item_rename_origin.take() {
            Some(origin) if origin.collection == collection && origin.index == index => origin,
            _ => ItemRenameOrigin {
                collection,
                index,
                folder: folders.folder_of(old_name).map(str::to_string),
            },
        };
        move_folder_entry(
            folders,
            &item_names,
            old_name,
            new_name,
            origin.folder.as_deref(),
        );
        self.item_rename_origin = Some(origin);
    }

    pub(crate) fn move_items_to_folder(
        &mut self,
        collection: FolderCollection,
        items: &[String],
        folder: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.item_rename_origin = None;
        let folders = self.project.folders.collection_mut(collection);
        if items.iter().all(|item| folders.folder_of(item) == folder) {
            return;
        }
        for item in items {
            folders.assign(item, folder);
        }
        if let Some(folder) = folder {
            self.expand_folder(collection, folder);
        }
        self.status_message = match folder {
            Some(folder) => format!("Movido para a pasta '{folder}': {}", describe_items(items)),
            None => format!("Fora de pastas: {}", describe_items(items)),
        };
        self.mark_project_dirty();
        cx.notify();
    }

    pub(crate) fn open_move_to_folder(
        &mut self,
        collection: FolderCollection,
        items: Vec<String>,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.list_context_menu = None;
        self.active_popover = Some(ActivePopover::MoveToFolder {
            collection,
            items,
            pos,
        });
        cx.notify();
    }

    pub(crate) fn render_move_menu_items(
        &self,
        menu: &ListContextMenu,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(collection) = folder_collection_of(menu.kind) else {
            return Vec::new();
        };
        let pos = menu.pos;
        let names = collection_item_names(&self.project, collection);
        let clicked_item: Vec<String> = names.get(menu.index).cloned().into_iter().collect();
        let filter = self.folder_filter(collection, cx);
        let filtered_items: Vec<String> = names
            .into_iter()
            .filter(|name| !filter.is_empty() && name.to_lowercase().contains(&filter))
            .collect();
        let mut menu_items = vec![
            Button::new("ctx-move-folder")
                .ghost()
                .label("Mover para pasta…")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_move_to_folder(collection, clicked_item.clone(), pos, cx);
                }))
                .into_any_element(),
        ];
        if filtered_items.len() > 1 {
            menu_items.push(
                Button::new("ctx-move-filtered")
                    .ghost()
                    .label(format!("Mover os {} filtrados…", filtered_items.len()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_move_to_folder(collection, filtered_items.clone(), pos, cx);
                    }))
                    .into_any_element(),
            );
        }
        menu_items
    }

    pub(crate) fn render_move_to_folder_popover(
        &self,
        collection: FolderCollection,
        items: Vec<String>,
        pos: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let folders = self.project.folders.collection(collection);
        let current = match items.as_slice() {
            [item] => folders.folder_of(item).map(str::to_string),
            _ => None,
        };
        let choices = folders.names().map(str::to_string).collect::<Vec<_>>();
        let has_folder = items.iter().any(|item| folders.folder_of(item).is_some());
        let title = format!("Mover {} para", describe_items(&items));
        let removed_items = items.clone();
        let created_items = items.clone();
        folder_popover("move-to-folder-popover", pos, window)
            .child(popover_title(title))
            .child(
                div()
                    .id("move-to-folder-choices")
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .max_h(px(FOLDER_CHOICES_MAX_HEIGHT))
                    .overflow_y_scroll()
                    .children(choices.into_iter().enumerate().map(|(position, folder)| {
                        let items = items.clone();
                        let is_current = current.as_ref() == Some(&folder);
                        Button::new(SharedString::from(format!("move-to-folder-{position}")))
                            .ghost()
                            .flex_none()
                            .h(px(CONTROL_HEIGHT))
                            .label(if is_current {
                                format!("✓ {folder}")
                            } else {
                                folder.clone()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_popover = None;
                                this.move_items_to_folder(collection, &items, Some(&folder), cx);
                                cx.notify();
                            }))
                    })),
            )
            .children(has_folder.then(|| {
                Button::new("move-to-folder-none")
                    .ghost()
                    .label("Tirar da pasta")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_popover = None;
                        this.move_items_to_folder(collection, &removed_items, None, cx);
                        cx.notify();
                    }))
            }))
            .child(div().h(px(1.0)).my(px(2.0)).bg(studio_border()))
            .child(
                Button::new("move-to-folder-new")
                    .ghost()
                    .label("Nova pasta…")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_folder_name_popover(
                            collection,
                            FolderNamePurpose::Create {
                                moved_items: created_items.clone(),
                            },
                            pos,
                            window,
                            cx,
                        );
                    })),
            )
            .into_any_element()
    }

    pub(crate) fn render_folder_menu_popover(
        &self,
        collection: FolderCollection,
        folder: String,
        pos: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let renamed_folder = folder.clone();
        folder_popover("folder-menu-popover", pos, window)
            .child(
                Button::new("folder-menu-rename")
                    .ghost()
                    .label("Renomear pasta…")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_folder_name_popover(
                            collection,
                            FolderNamePurpose::Rename {
                                folder: renamed_folder.clone(),
                            },
                            pos,
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                Button::new("folder-menu-delete")
                    .ghost()
                    .label("Desfazer pasta")
                    .tooltip("Os itens voltam para a lista; nenhum é excluído")
                    .text_color(studio_danger())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_popover = None;
                        this.item_rename_origin = None;
                        this.project.folders.collection_mut(collection).remove(&folder);
                        this.status_message =
                            format!("Pasta '{folder}' desfeita; os itens continuam na lista");
                        this.mark_project_dirty();
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    pub(crate) fn render_folder_name_popover(
        &self,
        purpose: &FolderNamePurpose,
        pos: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, action) = match purpose {
            FolderNamePurpose::Create { .. } => ("Nova pasta", "Criar"),
            FolderNamePurpose::Rename { .. } => ("Renomear pasta", "Renomear"),
        };
        folder_popover("folder-name-popover", pos, window)
            .gap(px(SPACE_2))
            .p(px(SPACE_2))
            .child(popover_title(title.to_string()))
            .child(Input::new(&self.folder_name_input))
            .children(self.folder_name_error.clone().map(|message| {
                div()
                    .text_xs()
                    .text_color(studio_danger())
                    .child(message)
            }))
            .child(
                Button::new("folder-name-confirm")
                    .label(action)
                    .h(px(CONTROL_HEIGHT))
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_folder_name(cx))),
            )
            .into_any_element()
    }

    pub(crate) fn confirm_folder_name(&mut self, cx: &mut Context<Self>) {
        let Some(ActivePopover::FolderName {
            collection,
            purpose,
            ..
        }) = self.active_popover.clone()
        else {
            return;
        };
        let raw_name = self.folder_name_input.read(cx).value().to_string();
        let folders = self.project.folders.collection_mut(collection);
        let outcome = match &purpose {
            FolderNamePurpose::Create { .. } => folders.create(&raw_name),
            FolderNamePurpose::Rename { folder } => folders.rename(folder, &raw_name),
        };
        match outcome {
            Ok(name) => {
                self.active_popover = None;
                self.item_rename_origin = None;
                self.expand_folder(collection, &name);
                self.status_message = match &purpose {
                    FolderNamePurpose::Create { .. } => format!("Pasta '{name}' criada"),
                    FolderNamePurpose::Rename { .. } => format!("Pasta renomeada para '{name}'"),
                };
                self.mark_project_dirty();
                if let FolderNamePurpose::Create { moved_items } = purpose
                    && !moved_items.is_empty()
                {
                    self.move_items_to_folder(collection, &moved_items, Some(&name), cx);
                }
            }
            Err(message) => self.folder_name_error = Some(message),
        }
        cx.notify();
    }

    fn open_folder_name_popover(
        &mut self,
        collection: FolderCollection,
        purpose: FolderNamePurpose,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial_name = match &purpose {
            FolderNamePurpose::Create { .. } => {
                self.project.folders.collection(collection).suggested_name()
            }
            FolderNamePurpose::Rename { folder } => folder.clone(),
        };
        self.folder_name_error = None;
        self.list_context_menu = None;
        self.folder_name_input.update(cx, |state: &mut InputState, cx| {
            state.set_value(initial_name, window, cx);
            state.focus(window, cx);
        });
        self.active_popover = Some(ActivePopover::FolderName {
            collection,
            purpose,
            pos,
        });
        cx.notify();
    }

    fn folder_filter(&self, collection: FolderCollection, cx: &App) -> String {
        let input = match collection {
            FolderCollection::Blocks => &self.block_filter_input,
            FolderCollection::Biomes => &self.biome_filter_input,
            FolderCollection::Structures => &self.structure_filter_input,
            FolderCollection::Mobs => &self.mob_filter_input,
            FolderCollection::Vegetation => self.vegetation_editor.input(VegetationInput::Filter),
            FolderCollection::Ores => &self.ore_editor.filter_input,
            FolderCollection::Sounds => &self.audio_editor.filter_input,
        };
        input.read(cx).value().to_lowercase()
    }

    fn expand_folder(&mut self, collection: FolderCollection, folder: &str) {
        let section = folder_section_id(collection, folder);
        self.set_section_expanded(&section);
    }
}

pub(crate) fn folder_collection_of(kind: ListCollectionKind) -> Option<FolderCollection> {
    match kind {
        ListCollectionKind::Blocks => Some(FolderCollection::Blocks),
        ListCollectionKind::Biomes => Some(FolderCollection::Biomes),
        ListCollectionKind::Structures => Some(FolderCollection::Structures),
        ListCollectionKind::Mobs => Some(FolderCollection::Mobs),
        ListCollectionKind::Vegetation => Some(FolderCollection::Vegetation),
        ListCollectionKind::Sounds => Some(FolderCollection::Sounds),
        ListCollectionKind::WfcPieces
        | ListCollectionKind::EcsComponents
        | ListCollectionKind::EcsSystems
        | ListCollectionKind::EcsSources
        | ListCollectionKind::Scripts => None,
    }
}

pub(crate) fn folder_collection_of_tab(tab: StudioTab) -> Option<FolderCollection> {
    match tab {
        StudioTab::Blocks => Some(FolderCollection::Blocks),
        StudioTab::Biomes => Some(FolderCollection::Biomes),
        StudioTab::Structures => Some(FolderCollection::Structures),
        StudioTab::Mobs => Some(FolderCollection::Mobs),
        StudioTab::Vegetation => Some(FolderCollection::Vegetation),
        StudioTab::Ores => Some(FolderCollection::Ores),
        StudioTab::Audio => Some(FolderCollection::Sounds),
        _ => None,
    }
}

pub(crate) fn foldered_entries(
    app: &VoxModStudioApp,
    collection: FolderCollection,
    rows: Vec<ListPanelRow>,
    has_filter: bool,
) -> Vec<ListPanelEntry> {
    group_rows(
        app.project.folders.collection(collection),
        rows,
        has_filter,
        |folder| app.is_section_collapsed(&folder_section_id(collection, folder)),
    )
}

pub(crate) fn folder_actions(
    collection: FolderCollection,
) -> ListPanelFolderActions<VoxModStudioApp> {
    ListPanelFolderActions {
        on_create: Rc::new(move |this, window, cx| {
            let pos = window.mouse_position();
            this.open_folder_name_popover(
                collection,
                FolderNamePurpose::Create { moved_items: Vec::new() },
                pos,
                window,
                cx,
            );
        }),
        on_toggle: Rc::new(move |this, folder, _, cx| {
            this.toggle_section(&folder_section_id(collection, folder), cx);
        }),
        on_context_menu: Rc::new(move |this, folder, pos, _, cx| {
            this.list_context_menu = None;
            this.active_popover = Some(ActivePopover::FolderMenu {
                collection,
                folder: folder.to_string(),
                pos,
            });
            cx.notify();
        }),
        on_move: Rc::new(move |this, index, folder, _, cx| {
            if let Some(item) = collection_item_names(&this.project, collection).get(index) {
                this.move_items_to_folder(collection, std::slice::from_ref(item), folder, cx);
            }
        }),
    }
}

fn disk_category_of(collection: FolderCollection) -> DiskCategory {
    match collection {
        FolderCollection::Blocks => DiskCategory::Block,
        FolderCollection::Biomes => DiskCategory::Biome,
        FolderCollection::Structures => DiskCategory::Structure,
        FolderCollection::Mobs => DiskCategory::Mob,
        FolderCollection::Vegetation => DiskCategory::Vegetation,
        FolderCollection::Ores => DiskCategory::Ore,
        FolderCollection::Sounds => DiskCategory::Sound,
    }
}

fn group_rows(
    folders: &ItemFolders,
    rows: Vec<ListPanelRow>,
    has_filter: bool,
    is_collapsed: impl Fn(&str) -> bool,
) -> Vec<ListPanelEntry> {
    let mut entries = Vec::with_capacity(rows.len());
    let mut folder_names: Vec<&str> = folders.names().collect();
    folder_names.sort_by_key(|name| name.to_lowercase());
    let mut grouped: Vec<(&str, Vec<ListPanelRow>)> =
        folder_names.into_iter().map(|name| (name, Vec::new())).collect();
    let mut loose_rows = Vec::new();
    for row in rows {
        let folder = folders.folder_of(&row.label);
        match grouped.iter_mut().find(|(name, _)| Some(*name) == folder) {
            Some((_, folder_rows)) => folder_rows.push(row),
            None => loose_rows.push(row),
        }
    }
    for (name, folder_rows) in grouped {
        if has_filter && folder_rows.is_empty() {
            continue;
        }
        let collapsed = !has_filter && is_collapsed(name);
        entries.push(ListPanelEntry::Folder(ListPanelFolder {
            name: name.to_string(),
            item_count: folder_rows.len(),
            collapsed,
            contains_selection: folder_rows.iter().any(|row| row.selected),
        }));
        if !collapsed {
            entries.extend(folder_rows.into_iter().map(|row| ListPanelEntry::Item {
                row,
                folder: Some(name.to_string()),
            }));
        }
    }
    entries.extend(
        loose_rows
            .into_iter()
            .map(|row| ListPanelEntry::Item { row, folder: None }),
    );
    entries
}

fn move_folder_entry(
    folders: &mut ItemFolders,
    item_names: &[String],
    old_name: &str,
    new_name: &str,
    folder: Option<&str>,
) {
    if !item_names.iter().any(|name| name == old_name) {
        folders.assign(old_name, None);
    }
    let shares_name = item_names.iter().filter(|name| *name == new_name).count() > 1;
    if !shares_name {
        folders.assign(new_name, folder);
    }
}

fn describe_items(items: &[String]) -> String {
    match items {
        [item] => format!("'{item}'"),
        _ => format!("{} itens", items.len()),
    }
}

fn folder_section_id(collection: FolderCollection, folder: &str) -> String {
    format!("folder-{collection:?}-{folder}")
}

pub(crate) fn folder_popover(id: &'static str, pos: Point<Pixels>, window: &Window) -> Stateful<Div> {
    let highest_top = (window.viewport_size().height - px(FOLDER_POPOVER_MAX_HEIGHT)).max(px(0.0));
    let highest_left = (window.viewport_size().width - px(FOLDER_POPOVER_WIDTH)).max(px(0.0));
    div()
        .id(id)
        .absolute()
        .left(pos.x.min(highest_left))
        .top(pos.y.min(highest_top))
        .w(px(FOLDER_POPOVER_WIDTH))
        .p(px(SPACE_1))
        .rounded(px(RADIUS_PANEL))
        .bg(studio_surface())
        .border_1()
        .border_color(studio_border())
        .text_color(studio_text())
        .shadow_md()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

pub(crate) fn popover_title(title: String) -> impl IntoElement {
    div()
        .px(px(SPACE_1))
        .text_xs()
        .text_color(studio_muted())
        .truncate()
        .child(title)
}

#[cfg(test)]
mod tests {
    use super::{group_rows, move_folder_entry};
    use crate::item_folders::ItemFolders;
    use crate::ui::controls::{ListPanelEntry, ListPanelRow};

    fn row(index: usize, label: &str) -> ListPanelRow {
        ListPanelRow {
            index,
            label: label.to_string(),
            badge: None,
            thumbnail: None,
            swatch: None,
            selected: false,
        }
    }

    fn sample_folders() -> ItemFolders {
        let mut folders = ItemFolders::default();
        for name in ["Vazia", "Madeiras"] {
            folders.create(name).expect("criar pasta");
        }
        folders.assign("oak_log", Some("Madeiras"));
        folders
    }

    fn describe(entries: &[ListPanelEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| match entry {
                ListPanelEntry::Folder(folder) => format!("{}/{}", folder.name, folder.item_count),
                ListPanelEntry::Item { row, .. } => row.label.clone(),
            })
            .collect()
    }

    #[test]
    fn rows_are_listed_under_their_folder() {
        let folders = sample_folders();
        let rows = || vec![row(0, "grama"), row(1, "oak_log")];
        let open = group_rows(&folders, rows(), false, |_| false);
        assert_eq!(describe(&open), ["Madeiras/1", "oak_log", "Vazia/0", "grama"]);
        let closed = group_rows(&folders, rows(), false, |_| true);
        assert_eq!(describe(&closed), ["Madeiras/1", "Vazia/0", "grama"]);
    }

    #[test]
    fn filter_opens_folders_and_hides_empty_ones() {
        let entries = group_rows(&sample_folders(), vec![row(1, "oak_log")], true, |_| true);
        assert_eq!(describe(&entries), ["Madeiras/1", "oak_log"]);
    }

    #[test]
    fn typing_through_another_item_name_keeps_both_folders() {
        let mut folders = ItemFolders::default();
        folders.assign("stone_a", Some("Pedras"));
        folders.assign("stone", Some("Outros"));
        let names = |edited: &str| vec!["stone".to_string(), edited.to_string()];
        for (old_name, new_name) in [
            ("stone_a", "stone_"),
            ("stone_", "stone"),
            ("stone", "stone_brick"),
        ] {
            move_folder_entry(
                &mut folders,
                &names(new_name),
                old_name,
                new_name,
                Some("Pedras"),
            );
        }
        assert_eq!(folders.folder_of("stone_brick"), Some("Pedras"));
        assert_eq!(folders.folder_of("stone"), Some("Outros"));
        assert_eq!(folders.folder_of("stone_a"), None);
    }
}
