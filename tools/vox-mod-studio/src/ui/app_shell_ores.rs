use std::collections::BTreeMap;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use crate::disk_index::DiskCategory;
use crate::model::ModProject;
use crate::ore_model::{OreAsset, duplicate_ore, rename_ore};
use crate::ore_preview::{OrePreviewMap, generate_ore_preview};
use crate::presets::{OrePresetKind, build_ore_preset};
use crate::ui::app_shell::VoxModStudioApp;
use crate::ui::viewport_image::ViewportImageCache;

pub(crate) struct OreEditorState {
    pub(crate) selected: usize,
    pub(crate) saved: Vec<OreAsset>,
    pub(crate) name_error: Option<String>,
    pub(crate) filter_input: Entity<InputState>,
    pub(crate) name_input: Entity<InputState>,
    pub(crate) block_input: Entity<InputState>,
    pub(crate) hosts_input: Entity<InputState>,
    pub(crate) biomes_input: Entity<InputState>,
    pub(crate) preview_image: ViewportImageCache,
    pub(crate) preview_map: Option<Arc<OrePreviewMap>>,
    pub(crate) preview_dirty: bool,
    pub(crate) preview_origin_x: i32,
    pub(crate) preview_slice_z: i32,
    pub(crate) preview_seed: u32,
    pub(crate) preview_hover: Option<[usize; 2]>,
    pub(crate) saved_paths: BTreeMap<String, String>,
    _subscriptions: Vec<Subscription>,
}

impl OreEditorState {
    pub(crate) fn new(
        project: &ModProject,
        window: &mut Window,
        cx: &mut Context<VoxModStudioApp>,
    ) -> Self {
        let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar minérios..."));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder("Nome do minério"));
        let block_input = cx.new(|cx| InputState::new(window, cx).placeholder("Bloco do minério"));
        let hosts_input = cx.new(|cx| InputState::new(window, cx).placeholder("#natural_stone, pedra"));
        let biomes_input = cx.new(|cx| InputState::new(window, cx).placeholder("Todos os biomas"));

        let subscriptions = vec![
            cx.subscribe(&name_input, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    let index = this.ore_editor.selected;
                    if index < this.project.ores.len() {
                        match rename_ore(&mut this.project, index, &text) {
                            Ok(new_name) => {
                                this.ore_editor.name_error = None;
                                this.project.disk_index.rename(
                                    DiskCategory::Ore,
                                    index,
                                    &text,
                                    &new_name,
                                );
                                this.ore_editor.preview_dirty = true;
                                this.mark_project_dirty();
                            }
                            Err(err) => {
                                this.ore_editor.name_error = Some(err);
                            }
                        }
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&block_input, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    if let Some(ore) = this.project.ores.get_mut(this.ore_editor.selected) {
                        ore.set_text("block", Some(text.trim()));
                        this.ore_editor.preview_dirty = true;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&hosts_input, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let hosts: Vec<String> = input
                        .read(cx)
                        .value()
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                    if let Some(ore) = this.project.ores.get_mut(this.ore_editor.selected) {
                        ore.set_texts("host_blocks", &hosts);
                        this.ore_editor.preview_dirty = true;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&biomes_input, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let biomes: Vec<String> = input
                        .read(cx)
                        .value()
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect();
                    if let Some(ore) = this.project.ores.get_mut(this.ore_editor.selected) {
                        ore.set_texts("biomes", &biomes);
                        this.ore_editor.preview_dirty = true;
                        this.mark_project_dirty();
                        cx.notify();
                    }
                }
            }),
            cx.subscribe(&filter_input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];

        Self {
            selected: 0,
            saved: project.ores.clone(),
            name_error: None,
            filter_input,
            name_input,
            block_input,
            hosts_input,
            biomes_input,
            preview_image: ViewportImageCache::default(),
            preview_map: None,
            preview_dirty: true,
            preview_origin_x: -128,
            preview_slice_z: 0,
            preview_seed: 13388,
            preview_hover: None,
            saved_paths: BTreeMap::new(),
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn reset(&mut self, project: &ModProject) {
        self.saved = project.ores.clone();
        self.selected = 0;
        self.name_error = None;
        self.preview_dirty = true;
    }

    pub(crate) fn mark_saved(&mut self, project: &ModProject) {
        self.saved = project.ores.clone();
    }
}

impl VoxModStudioApp {
    pub(crate) fn sync_ore_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ore_editor.selected >= self.project.ores.len() {
            self.ore_editor.selected = self.project.ores.len().saturating_sub(1);
        }
        if let Some(ore) = self.project.ores.get(self.ore_editor.selected) {
            let name = ore.name().to_string();
            let block = ore.text("block").unwrap_or("").to_string();
            let hosts = ore.texts("host_blocks").join(", ");
            let biomes = ore.texts("biomes").join(", ");
            self.ore_editor
                .name_input
                .update(cx, |input, cx| input.set_value(name, window, cx));
            self.ore_editor
                .block_input
                .update(cx, |input, cx| input.set_value(block, window, cx));
            self.ore_editor
                .hosts_input
                .update(cx, |input, cx| input.set_value(hosts, window, cx));
            self.ore_editor
                .biomes_input
                .update(cx, |input, cx| input.set_value(biomes, window, cx));
        }
        self.ore_editor.name_error = None;
        self.ore_editor.preview_dirty = true;
    }

    pub(crate) fn focus_ore_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ore_editor
            .filter_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
    }

    pub(crate) fn refresh_ore_preview(&mut self, window: &mut Window) {
        if !self.ore_editor.preview_dirty {
            return;
        }
        self.ore_editor.preview_dirty = false;
        let selected_ore = self.project.ores.get(self.ore_editor.selected);
        let map = generate_ore_preview(
            &self.project,
            selected_ore,
            self.ore_editor.preview_seed,
            self.ore_editor.preview_origin_x,
            self.ore_editor.preview_slice_z,
        );
        let mut bgra = map.rgba.clone();
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        self.ore_editor.preview_image.update_bgra(
            window,
            map.width as u32,
            map.height as u32,
            bgra,
        );
        self.ore_editor.preview_map = Some(map);
    }

    pub(crate) fn add_ore_from_preset(
        &mut self,
        preset: OrePresetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ore = build_ore_preset(&self.project, preset);
        self.project.ores.push(ore);
        self.ore_editor.selected = self.project.ores.len().saturating_sub(1);
        self.sync_ore_controls(window, cx);
        self.mark_project_dirty();
        self.revalidate();
        cx.notify();
    }

    pub(crate) fn duplicate_ore_item(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(new_index) = duplicate_ore(&mut self.project, index) {
            self.ore_editor.selected = new_index;
            self.sync_ore_controls(window, cx);
            self.mark_project_dirty();
            self.revalidate();
            cx.notify();
        }
    }

    pub(crate) fn delete_ore_item(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < self.project.ores.len() {
            let removed = self.project.ores.remove(index);
            self.project.disk_index.forget(removed.relative_path());
            self.sync_ore_controls(window, cx);
            self.mark_project_dirty();
            self.revalidate();
            cx.notify();
        }
    }

    pub(crate) fn discard_ore_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project.ores = self.ore_editor.saved.clone();
        self.sync_ore_controls(window, cx);
        self.revalidate();
        self.status_message = "Edições de minérios descartadas".to_string();
        cx.notify();
    }
}
