use tracing::info;

use crate::config::{
    AUDIO_VOLUME_PERCENT_MAX, AcousticQuality, AoMode, AudioConfig, CloudMode, Config, DirectLightMode, GiMode, GiQuality, LightingMode, ParticleMode,
    RenderQualityPreset, SCHEDULER_BIOME_MAP_INTERVAL_TICKS_MAX,
    SCHEDULER_BIOME_TILES_PER_STEP_MAX, SCHEDULER_CHUNK_TICKER_INTERVAL_TICKS_MAX,
    SCHEDULER_COLLIDER_DISPATCH_BUDGET_MAX, SCHEDULER_COLLIDER_INTERVAL_TICKS_MAX,
    SCHEDULER_FLUID_AUDIT_INTERVAL_TICKS_MAX, SCHEDULER_FLUID_INTERVAL_TICKS_MAX,
    SCHEDULER_FLUID_SUBSTEPS_PER_TICK_MAX, SCHEDULER_HYDROLOGY_INTERVAL_TICKS_MAX,
    SCHEDULER_HYDROLOGY_ROWS_PER_BAND_MAX, SCHEDULER_HYDROLOGY_ROWS_PER_BAND_MIN,
    SCHEDULER_LARGE_AREAS_INTERVAL_TICKS_MAX, SCHEDULER_WIND_INTERVAL_TICKS_MAX,
    SCHEDULER_WIND_PAGES_PER_TICK_MAX, SchedulerPreset, ShadowMode, SimulationSchedulerConfig,
    SurfaceCacheFilterMode,
};
use crate::world_save::WorldSaveStatus;

const UI_HUD_FPS_SAMPLE_COUNT: usize = 60;
const HOURS_PER_DAY: f32 = 24.0;
const LAST_SELECTABLE_HOUR: f32 = 23.99;
const SELECTOR_COLUMNS: usize = 10;
const SELECTOR_TILE_SPACING: f32 = 6.0;
const SELECTOR_TILE_HEIGHT: f32 = 88.0;
const SELECTOR_ROW_HEIGHT: f32 = SELECTOR_TILE_HEIGHT + SELECTOR_TILE_SPACING;
const SELECTOR_ICON_SIZE: f32 = 52.0;
const SELECTOR_MAX_WIDTH: f32 = 960.0;
const SELECTOR_MAX_HEIGHT: f32 = 560.0;
const RENDER_SCALE_STEPS_PERCENT: [u32; 7] = [50, 60, 70, 75, 80, 90, 100];
const VISION_LIMIT_CHOICES: [u32; 7] = [0, 6, 8, 10, 12, 16, 20];
const SHADOW_DISTANCE_CHOICE_MAX: u32 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SelectorTab {
    #[default]
    Blocks,
    Mobs,
}

#[derive(Clone, Copy, Debug)]
pub struct SelectorBlockEntry<'a> {
    pub block_id: u32,
    pub full_name: &'a str,
    pub display_name: &'a str,
    pub icon_texture_id: egui::TextureId,
}

#[derive(Clone, Copy, Debug)]
pub struct SelectorMobEntry<'a> {
    pub species_id: u16,
    pub full_name: &'a str,
    pub display_name: &'a str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UiSelectorActions {
    pub selected_block: Option<u32>,
    pub selected_mob_species: Option<u16>,
    pub dropped_block: Option<(u32, [f32; 2])>,
    pub dragging_pointer: Option<[f32; 2]>,
    pub clicked_outside_point: Option<[f32; 2]>,
    pub right_clicked_outside_point: Option<[f32; 2]>,
}

#[derive(Clone, Debug)]
struct DraggedBlock {
    block_id: u32,
    icon_texture_id: egui::TextureId,
    display_name: String,
}

pub struct UiHudMetrics<'a> {
    pub loaded_count: u32,
    pub visible_count: u32,
    pub selected_block: u32,
    pub selected_block_name: Option<&'a str>,
    pub selected_mob_name: Option<&'a str>,
    pub gpu_milliseconds: Option<f64>,
    pub ui_overflowed: bool,
    pub heavy_queue_overflowed: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UiMenuActions {
    pub save_requested: bool,
    pub resume_requested: bool,
    pub exit_requested: bool,
    pub world_save_requested: bool,
    pub day_fraction: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SettingsMenuTab {
    #[default]
    Graphics,
    Simulation,
    Audio,
}

pub struct UiHudState {
    mode_active: bool,
    menu_tab: SettingsMenuTab,
    selector_open: bool,
    selector_just_opened: bool,
    selector_tab: SelectorTab,
    selector_search: String,
    dragging_block: Option<DraggedBlock>,
    metrics_visible: bool,
    save_status: Option<String>,
    world_save_status: Option<WorldSaveStatus>,
    fps_samples: [f64; UI_HUD_FPS_SAMPLE_COUNT],
    fps_sample_count: usize,
    fps_sample_position: usize,
}

impl Default for UiHudState {
    fn default() -> Self {
        Self::new()
    }
}

impl UiHudState {
    pub fn new() -> Self {
        Self {
            mode_active: false,
            menu_tab: SettingsMenuTab::Graphics,
            selector_open: false,
            selector_just_opened: false,
            selector_tab: SelectorTab::Blocks,
            selector_search: String::new(),
            dragging_block: None,
            metrics_visible: false,
            save_status: None,
            world_save_status: None,
            fps_samples: [0.0; UI_HUD_FPS_SAMPLE_COUNT],
            fps_sample_count: 0,
            fps_sample_position: 0,
        }
    }

    pub fn metrics_visible(&self) -> bool {
        self.metrics_visible
    }

    pub fn toggle_metrics(&mut self) -> bool {
        self.metrics_visible = !self.metrics_visible;
        info!(
            "Metricas HUD {}",
            if self.metrics_visible {
                "ATIVAS"
            } else {
                "ocultas"
            }
        );
        self.metrics_visible
    }

    pub fn set_mode_active(&mut self, active: bool) {
        self.mode_active = active;
        if active {
            self.dragging_block = None;
        }
    }

    pub fn set_save_status(&mut self, message: String) {
        self.save_status = Some(message);
    }

    pub fn set_world_save_status(&mut self, status: Option<WorldSaveStatus>) {
        self.world_save_status = status;
    }

    pub fn mode_active(&self) -> bool {
        self.mode_active
    }

    pub fn selector_open(&self) -> bool {
        self.selector_open
    }

    pub fn set_selector_open(&mut self, open: bool) {
        self.selector_open = open;
        if open {
            self.mode_active = false;
            self.selector_just_opened = true;
        } else {
            self.dragging_block = None;
        }
    }

    pub fn toggle_selector_modal(&mut self) -> bool {
        self.selector_open = !self.selector_open;
        if self.selector_open {
            self.mode_active = false;
            self.selector_just_opened = true;
        } else {
            self.dragging_block = None;
        }
        info!(
            "Modal seletor {}",
            if self.selector_open { "ABERTO" } else { "fechado" }
        );
        self.selector_open
    }

    pub fn ui_blocking_input(&self) -> bool {
        self.mode_active || self.selector_open
    }

    pub fn toggle_mode(&mut self) -> bool {
        if self.selector_open {
            self.selector_open = false;
            self.dragging_block = None;
            info!("Modal seletor fechado");
            return self.ui_blocking_input();
        }
        self.mode_active = !self.mode_active;
        info!(
            "Modo UI {}",
            if self.mode_active { "ATIVO" } else { "inativo" }
        );
        self.mode_active
    }

    pub fn record_frame_delta(&mut self, delta_seconds: f64) {
        if delta_seconds > 0.0 {
            self.fps_samples[self.fps_sample_position] = delta_seconds;
            self.fps_sample_position = (self.fps_sample_position + 1) % UI_HUD_FPS_SAMPLE_COUNT;
            self.fps_sample_count = (self.fps_sample_count + 1).min(UI_HUD_FPS_SAMPLE_COUNT);
        }
    }

    pub fn build_window(&self, egui_ctx: &egui::Context, metrics: &UiHudMetrics<'_>) {
        if !self.metrics_visible {
            return;
        }
        let average_dt = self.fps_average();
        let (fps_text, cpu_text) = if average_dt > 0.0 {
            (
                format!("{:.1}", 1.0 / average_dt),
                format!("{:.2}", average_dt * 1000.0),
            )
        } else {
            ("aquecendo".to_owned(), "aquecendo".to_owned())
        };
        let gpu_text = match metrics.gpu_milliseconds {
            Some(ms) => format!("{:.2}", ms),
            None => "n/d".to_owned(),
        };
        let block_text = match metrics.selected_block_name {
            Some(name) if !name.is_empty() => format!("{} ({})", name, metrics.selected_block),
            _ => format!("{}", metrics.selected_block),
        };

        egui::Window::new("Estatisticas")
            .fixed_pos([10.0, 10.0])
            .resizable(false)
            .collapsible(false)
            .show(egui_ctx, |ui| {
                ui.label(format!("FPS: {}", fps_text));
                ui.label(format!("CPU: {} ms", cpu_text));
                ui.label(format!("GPU: {} ms", gpu_text));
                ui.label(format!("Chunks carregados: {}", metrics.loaded_count));
                ui.label(format!("Chunks renderizados: {}", metrics.visible_count));
                ui.label(format!("Bloco selecionado: {}", block_text));
                if let Some(mob_name) = metrics.selected_mob_name
                    && !mob_name.is_empty()
                {
                    ui.label(format!("Mob selecionado: {}", mob_name));
                }
                if metrics.ui_overflowed {
                    ui.label("OVERFLOW de elementos");
                }
                if metrics.heavy_queue_overflowed {
                    ui.label("OVERFLOW fila heavy");
                }
            });
    }

    pub fn build_selected_block_label(
        &self,
        egui_ctx: &egui::Context,
        selected_block: u32,
        selected_block_name: Option<&str>,
        selected_mob_name: Option<&str>,
    ) {
        if selected_block == 0 {
            return;
        }
        let block_text = match selected_block_name {
            Some(name) if !name.is_empty() => format!("{} ({})", name, selected_block),
            _ => format!("Bloco {}", selected_block),
        };
        egui::Area::new(egui::Id::new("selected_block_hud"))
            .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(96.0, -34.0))
            .interactable(false)
            .show(egui_ctx, |ui| {
                egui::Frame::window(ui.style())
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.label(block_text);
                        if let Some(mob_name) = selected_mob_name
                            && !mob_name.is_empty()
                        {
                            ui.label(format!("[E] Mob: {}", mob_name));
                        }
                    });
            });
    }

    pub fn build_selector_modal(
        &mut self,
        egui_ctx: &egui::Context,
        blocks: &[SelectorBlockEntry<'_>],
        mobs: &[SelectorMobEntry<'_>],
        selected_block: u32,
        selected_mob_species: u16,
    ) -> UiSelectorActions {
        let mut actions = UiSelectorActions::default();
        if !self.selector_open {
            return actions;
        }
        let _zone = vox_tracy::zone_span("ui_selector_modal");

        let screen_size = egui_ctx.screen_rect().size();
        let modal_width = (screen_size.x - 64.0).clamp(520.0, SELECTOR_MAX_WIDTH);
        let modal_height = (screen_size.y - 160.0).clamp(280.0, SELECTOR_MAX_HEIGHT);
        let query_lower = self.selector_search.trim().to_lowercase();

        let filtered_blocks: Vec<SelectorBlockEntry<'_>> = blocks
            .iter()
            .copied()
            .filter(|entry| {
                matches_search_query(
                    &query_lower,
                    entry.display_name,
                    entry.full_name,
                    entry.block_id,
                )
            })
            .collect();
        let filtered_mobs: Vec<SelectorMobEntry<'_>> = mobs
            .iter()
            .copied()
            .filter(|entry| {
                matches_search_query(
                    &query_lower,
                    entry.display_name,
                    entry.full_name,
                    u32::from(entry.species_id),
                )
            })
            .collect();

        let active_block_name = blocks
            .iter()
            .find(|entry| entry.block_id == selected_block)
            .map(|entry| entry.display_name);
        let active_mob_name = mobs
            .iter()
            .find(|entry| entry.species_id == selected_mob_species)
            .map(|entry| entry.display_name);

        let window_response = egui::Window::new("Catalogo")
            .id(egui::Id::new("tab_selector_modal"))
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, -44.0))
            .fixed_size(egui::vec2(modal_width, modal_height))
            .collapsible(false)
            .resizable(false)
            .show(egui_ctx, |ui| {
                ui.horizontal(|ui| {
                    let blocks_label = format!("Blocos ({})", blocks.len());
                    if ui
                        .selectable_label(self.selector_tab == SelectorTab::Blocks, blocks_label)
                        .clicked()
                    {
                        self.selector_tab = SelectorTab::Blocks;
                    }
                    let mobs_label = format!("Mobs ({})", mobs.len());
                    if ui
                        .selectable_label(self.selector_tab == SelectorTab::Mobs, mobs_label)
                        .clicked()
                    {
                        self.selector_tab = SelectorTab::Mobs;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("Tab para fechar")
                                .small()
                                .color(egui::Color32::from_rgb(170, 176, 186)),
                        );
                    });
                });

                ui.separator();

                ui.horizontal(|ui| {
                    let clear_width = if self.selector_search.is_empty() {
                        0.0
                    } else {
                        68.0
                    };
                    let search_width = (ui.available_width() - clear_width).max(160.0);
                    let search_response = ui.add_sized(
                        [search_width, 24.0],
                        egui::TextEdit::singleline(&mut self.selector_search)
                            .hint_text("Pesquisar por nome ou ID..."),
                    );
                    if self.selector_just_opened {
                        search_response.request_focus();
                        self.selector_just_opened = false;
                    }
                    if !self.selector_search.is_empty() && ui.button("Limpar").clicked() {
                        self.selector_search.clear();
                    }
                });

                ui.add_space(6.0);
                let scroll_height = (ui.available_height() - 34.0).max(120.0);

                match self.selector_tab {
                    SelectorTab::Blocks => {
                        if filtered_blocks.is_empty() {
                            ui.label("Nenhum bloco encontrado.");
                        } else {
                            let total_rows = filtered_blocks.len().div_ceil(SELECTOR_COLUMNS);
                            egui::ScrollArea::vertical()
                                .id_salt(SelectorTab::Blocks)
                                .auto_shrink([false, false])
                                .drag_to_scroll(false)
                                .max_height(scroll_height)
                                .show_rows(ui, SELECTOR_ROW_HEIGHT, total_rows, |ui, row_range| {
                                    let tile_width = compute_selector_tile_width(ui.available_width());
                                    for row_index in row_range {
                                        let start = row_index * SELECTOR_COLUMNS;
                                        let end = (start + SELECTOR_COLUMNS).min(filtered_blocks.len());
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = SELECTOR_TILE_SPACING;
                                            for entry in &filtered_blocks[start..end] {
                                                let is_selected = entry.block_id == selected_block;
                                                let (clicked, drag_started) = draw_selector_tile(
                                                    ui,
                                                    tile_width,
                                                    entry.display_name,
                                                    entry.full_name,
                                                    entry.block_id,
                                                    is_selected,
                                                    Some(entry.icon_texture_id),
                                                );
                                                if drag_started {
                                                    self.dragging_block = Some(DraggedBlock {
                                                        block_id: entry.block_id,
                                                        icon_texture_id: entry.icon_texture_id,
                                                        display_name: entry.display_name.to_owned(),
                                                    });
                                                } else if clicked {
                                                    actions.selected_block = Some(entry.block_id);
                                                }
                                            }
                                        });
                                        ui.add_space(SELECTOR_TILE_SPACING);
                                    }
                                });
                        }
                    }
                    SelectorTab::Mobs => {
                        if filtered_mobs.is_empty() {
                            ui.label("Nenhum mob encontrado.");
                        } else {
                            let total_rows = filtered_mobs.len().div_ceil(SELECTOR_COLUMNS);
                            egui::ScrollArea::vertical()
                                .id_salt(SelectorTab::Mobs)
                                .auto_shrink([false, false])
                                .max_height(scroll_height)
                                .show_rows(ui, SELECTOR_ROW_HEIGHT, total_rows, |ui, row_range| {
                                    let tile_width = compute_selector_tile_width(ui.available_width());
                                    for row_index in row_range {
                                        let start = row_index * SELECTOR_COLUMNS;
                                        let end = (start + SELECTOR_COLUMNS).min(filtered_mobs.len());
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = SELECTOR_TILE_SPACING;
                                            for entry in &filtered_mobs[start..end] {
                                                let is_selected =
                                                    entry.species_id == selected_mob_species;
                                                let (clicked, _) = draw_selector_tile(
                                                    ui,
                                                    tile_width,
                                                    entry.display_name,
                                                    entry.full_name,
                                                    u32::from(entry.species_id),
                                                    is_selected,
                                                    None,
                                                );
                                                if clicked {
                                                    actions.selected_mob_species =
                                                        Some(entry.species_id);
                                                }
                                            }
                                        });
                                        ui.add_space(SELECTOR_TILE_SPACING);
                                    }
                                });
                        }
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
                    let block_summary = match active_block_name {
                        Some(name) if !name.is_empty() => format!("{} ({})", name, selected_block),
                        _ => format!("ID {}", selected_block),
                    };
                    let mob_summary = match active_mob_name {
                        Some(name) if !name.is_empty() => {
                            format!("{} ({})", name, selected_mob_species)
                        }
                        _ => format!("ID {}", selected_mob_species),
                    };
                    ui.label(format!("Bloco: {}", block_summary));
                    ui.separator();
                    ui.label(format!("[E] Mob: {}", mob_summary));
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Arraste para a hotbar | Botao direito limpa")
                            .small()
                            .color(egui::Color32::from_rgb(170, 176, 186)),
                    );
                });
            });

        if let Some(dragged) = self.dragging_block.clone() {
            let (pointer_pos, primary_down) = egui_ctx.input(|input| {
                (
                    input.pointer.latest_pos(),
                    input.pointer.primary_down(),
                )
            });
            if primary_down {
                if let Some(pos) = pointer_pos {
                    actions.dragging_pointer = Some([pos.x, pos.y]);
                    egui::Area::new(egui::Id::new("dragged_block_ghost"))
                        .order(egui::Order::Tooltip)
                        .interactable(false)
                        .fixed_pos(pos - egui::vec2(26.0, 26.0))
                        .show(egui_ctx, |ui| {
                            egui::Frame::window(ui.style())
                                .inner_margin(egui::Margin::same(4))
                                .show(ui, |ui| {
                                    ui.vertical_centered(|ui| {
                                        let rect = egui::Rect::from_min_size(
                                            ui.cursor().min,
                                            egui::vec2(44.0, 44.0),
                                        );
                                        ui.allocate_space(egui::vec2(44.0, 44.0));
                                        ui.painter().image(
                                            dragged.icon_texture_id,
                                            rect,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            egui::Color32::WHITE,
                                        );
                                        ui.label(
                                            egui::RichText::new(truncate_tile_label(
                                                &dragged.display_name,
                                                12,
                                            ))
                                            .small(),
                                        );
                                    });
                                });
                        });
                }
            } else {
                if let Some(pos) = pointer_pos {
                    actions.dropped_block = Some((dragged.block_id, [pos.x, pos.y]));
                }
                self.dragging_block = None;
            }
        } else if let Some(inner_response) = window_response {
            let modal_rect = inner_response.response.rect;
            let (primary_clicked, secondary_clicked, press_pos) = egui_ctx.input(|input| {
                (
                    input.pointer.primary_clicked(),
                    input.pointer.secondary_clicked(),
                    input.pointer.interact_pos(),
                )
            });
            if let Some(pos) = press_pos
                && !modal_rect.contains(pos)
            {
                if primary_clicked {
                    actions.clicked_outside_point = Some([pos.x, pos.y]);
                } else if secondary_clicked {
                    actions.right_clicked_outside_point = Some([pos.x, pos.y]);
                }
            }
        }

        actions
    }

    pub fn build_menu_window(
        &mut self,
        egui_ctx: &egui::Context,
        config: &mut Config,
        day_fraction: f32,
        job_worker_count: usize,
    ) -> UiMenuActions {
        let mut actions = UiMenuActions::default();
        if !self.mode_active {
            return actions;
        }
        egui::Window::new("Configuracoes")
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .resizable(false)
            .collapsible(false)
            .show(egui_ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.menu_tab, SettingsMenuTab::Graphics, "Graficos");
                    ui.selectable_value(
                        &mut self.menu_tab,
                        SettingsMenuTab::Simulation,
                        "Simulacao",
                    );
                    ui.selectable_value(&mut self.menu_tab, SettingsMenuTab::Audio, "Som");
                });
                ui.separator();

                if self.menu_tab == SettingsMenuTab::Simulation {
                    draw_scheduler_settings(ui, &mut config.scheduler, job_worker_count);
                    ui.separator();
                } else if self.menu_tab == SettingsMenuTab::Audio {
                    draw_audio_settings(ui, &mut config.audio);
                    ui.separator();
                } else {
                let current_preset = config.detect_quality_preset();
                let preset_label = match current_preset {
                    Some(RenderQualityPreset::Unlit) => "Unlit",
                    Some(RenderQualityPreset::Light) => "Leve",
                    Some(RenderQualityPreset::Low) => "Baixo",
                    Some(RenderQualityPreset::Medium) => "Medio",
                    Some(RenderQualityPreset::High) => "Alto",
                    Some(RenderQualityPreset::HighGi) => "Alto + GI leve",
                    Some(RenderQualityPreset::Ultra) => "Ultra",
                    None => "Customizado",
                };
                egui::ComboBox::from_label("Preset")
                    .selected_text(preset_label)
                    .show_ui(ui, |ui| {
                        let options = [
                            (RenderQualityPreset::Unlit, "Unlit"),
                            (RenderQualityPreset::Light, "Leve"),
                            (RenderQualityPreset::Low, "Baixo"),
                            (RenderQualityPreset::Medium, "Medio"),
                            (RenderQualityPreset::High, "Alto"),
                            (RenderQualityPreset::HighGi, "Alto + GI leve"),
                            (RenderQualityPreset::Ultra, "Ultra"),
                        ];
                        for (preset, label) in options {
                            if ui
                                .selectable_label(current_preset == Some(preset), label)
                                .clicked()
                            {
                                config.apply_quality_preset(preset);
                            }
                        }
                    });

                draw_resolution_and_distance_settings(ui, config);
                draw_atmosphere_settings(ui, config);
                actions.day_fraction = draw_time_of_day(ui, day_fraction);

                ui.separator();

                let settings = &mut config.render_features;
                let surface_cache_ray_budget = &mut config.surface_cache_ray_budget;
                let mut is_lit = settings.is_lit();
                if ui.checkbox(&mut is_lit, "Iluminacao ativa").changed() {
                    settings.lighting_mode = if is_lit {
                        LightingMode::Lit
                    } else {
                        LightingMode::Unlit
                    };
                }

                ui.add_enabled_ui(settings.is_lit(), |ui| {
                    let shadow_label = match settings.shadow_mode {
                        ShadowMode::Off => "Desativadas",
                        ShadowMode::SunOnly => "Somente Sol",
                        ShadowMode::Full => "Completas",
                    };
                    egui::ComboBox::from_label("Sombras")
                        .selected_text(shadow_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut settings.shadow_mode,
                                ShadowMode::Off,
                                "Desativadas",
                            );
                            ui.selectable_value(
                                &mut settings.shadow_mode,
                                ShadowMode::SunOnly,
                                "Somente Sol",
                            );
                            ui.selectable_value(
                                &mut settings.shadow_mode,
                                ShadowMode::Full,
                                "Completas",
                            );
                        });

                    let ao_label = match settings.ao_mode {
                        AoMode::Off => "Desativado",
                        AoMode::VoxelCorner => "Voxel",
                    };
                    egui::ComboBox::from_label("Ambient Occlusion")
                        .selected_text(ao_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut settings.ao_mode, AoMode::Off, "Desativado");
                            ui.selectable_value(
                                &mut settings.ao_mode,
                                AoMode::VoxelCorner,
                                "Voxel",
                            );
                        });

                    let direct_label = match settings.direct_light_mode {
                        DirectLightMode::Off => "Desativadas",
                        DirectLightMode::GridDirect => "Grid Direto",
                        DirectLightMode::RestirDi => "ReSTIR DI",
                    };
                    egui::ComboBox::from_label("Luzes Locais")
                        .selected_text(direct_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut settings.direct_light_mode,
                                DirectLightMode::Off,
                                "Desativadas",
                            );
                            ui.selectable_value(
                                &mut settings.direct_light_mode,
                                DirectLightMode::GridDirect,
                                "Grid Direto",
                            );
                            ui.selectable_value(
                                &mut settings.direct_light_mode,
                                DirectLightMode::RestirDi,
                                "ReSTIR DI",
                            );
                        });

                    let gi_label = match settings.gi_mode {
                        GiMode::Off => "Desativado",
                        GiMode::WavefrontPtRestirGi => "Wavefront PT",
                        GiMode::SurfaceCacheGi => "Surface Cache (World)",
                    };
                    egui::ComboBox::from_label("Path Tracing / GI")
                        .selected_text(gi_label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut settings.gi_mode, GiMode::Off, "Desativado");
                            ui.selectable_value(
                                &mut settings.gi_mode,
                                GiMode::WavefrontPtRestirGi,
                                "Wavefront PT",
                            );
                            ui.selectable_value(
                                &mut settings.gi_mode,
                                GiMode::SurfaceCacheGi,
                                "Surface Cache (World)",
                            );
                        });

                    if settings.gi_surface_cache_active() {
                        let filter_label = match settings.surface_cache_filter {
                            SurfaceCacheFilterMode::Bilinear => "Bilinear",
                            SurfaceCacheFilterMode::Nearest => "Nearest",
                        };
                        egui::ComboBox::from_label("Filtro Surface Cache")
                            .selected_text(filter_label)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut settings.surface_cache_filter,
                                    SurfaceCacheFilterMode::Bilinear,
                                    "Bilinear",
                                );
                                ui.selectable_value(
                                    &mut settings.surface_cache_filter,
                                    SurfaceCacheFilterMode::Nearest,
                                    "Nearest",
                                );
                            });

                        egui::ComboBox::from_label("Orcamento de Raios (GI)")
                            .selected_text(format!("{}", *surface_cache_ray_budget))
                            .show_ui(ui, |ui| {
                                for budget in [65_536u32, 131_072, 200_000, 262_144, 393_216, 524_288] {
                                    ui.selectable_value(
                                        surface_cache_ray_budget,
                                        budget,
                                        format!("{budget}"),
                                    );
                                }
                            });
                    }

                    ui.add_enabled_ui(settings.gi_mode == GiMode::WavefrontPtRestirGi, |ui| {
                        egui::ComboBox::from_label("Luz Indireta")
                            .selected_text(gi_quality_label(settings.gi_quality))
                            .show_ui(ui, |ui| {
                                for quality in [GiQuality::Full, GiQuality::Reduced] {
                                    ui.selectable_value(
                                        &mut settings.gi_quality,
                                        quality,
                                        gi_quality_label(quality),
                                    );
                                }
                            });
                    });

                    ui.add_enabled(
                        settings.gi_active(),
                        egui::Checkbox::new(
                            &mut settings.gi_bounce_shadows,
                            "Sombras de Bounce (GI)",
                        ),
                    );
                });

                ui.separator();
                }
                if ui.button("Salvar no vox.ini").clicked() {
                    actions.save_requested = true;
                }
                if let Some(status) = &self.save_status {
                    ui.label(status);
                }
                ui.separator();
                if let Some(world_save_status) = &self.world_save_status {
                    let saving = *world_save_status == WorldSaveStatus::Saving;
                    if ui
                        .add_enabled(!saving, egui::Button::new("Salvar mundo"))
                        .clicked()
                    {
                        actions.world_save_requested = true;
                    }
                    if let Some(message) = world_save_message(world_save_status) {
                        ui.label(message);
                    }
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    if ui.button("Continuar").clicked() {
                        actions.resume_requested = true;
                    }
                    if ui.button("Sair").clicked() {
                        actions.exit_requested = true;
                    }
                });
            });
        actions
    }

    pub fn average_frame_delta_seconds(&self) -> f64 {
        self.fps_average()
    }

    fn fps_average(&self) -> f64 {
        if self.fps_sample_count < UI_HUD_FPS_SAMPLE_COUNT {
            return 0.0;
        }
        let total: f64 = self.fps_samples.iter().sum();
        total / (self.fps_sample_count as f64)
    }
}

pub fn display_item_name(full_name: &str) -> &str {
    match full_name.split_once(':') {
        Some((_, suffix)) if !suffix.is_empty() => suffix,
        _ => full_name,
    }
}

fn scheduler_preset_label(preset: SchedulerPreset) -> &'static str {
    match preset {
        SchedulerPreset::Performance => "Performance",
        SchedulerPreset::Balanced => "Equilibrado",
        SchedulerPreset::HighFidelity => "Alta Fidelidade",
    }
}

fn draw_audio_settings(ui: &mut egui::Ui, audio: &mut AudioConfig) {
    for (label, volume) in [
        ("Volume geral", &mut audio.master),
        ("Ambiente", &mut audio.ambience),
        ("Efeitos", &mut audio.effects),
        ("Criaturas", &mut audio.mobs),
        ("Musica", &mut audio.music),
        ("Interface", &mut audio.ui),
    ] {
        ui.add(
            egui::Slider::new(volume, 0..=AUDIO_VOLUME_PERCENT_MAX)
                .text(label)
                .suffix("%"),
        );
    }
    let quality_label = |quality| match quality {
        AcousticQuality::Off => "Desligada",
        AcousticQuality::Occlusion => "Paredes abafam o som",
        AcousticQuality::Full => "Completa (eco e portas)",
    };
    egui::ComboBox::from_label("Acustica do ambiente")
        .selected_text(quality_label(audio.quality))
        .show_ui(ui, |ui| {
            for quality in [
                AcousticQuality::Off,
                AcousticQuality::Occlusion,
                AcousticQuality::Full,
            ] {
                ui.selectable_value(&mut audio.quality, quality, quality_label(quality));
            }
        });
}

fn draw_tick_interval_slider(
    ui: &mut egui::Ui,
    label: &str,
    ticks: &mut u32,
    max_ticks: u32,
) {
    ui.add(
        egui::Slider::new(ticks, 1..=max_ticks)
            .text(label)
            .custom_formatter(|value, _| {
                let rounded = value.round().max(1.0) as u32;
                let hertz = 60.0 / f64::from(rounded);
                format!("{rounded} ticks ({hertz:.1} Hz)")
            }),
    );
}

fn draw_scheduler_settings(
    ui: &mut egui::Ui,
    scheduler: &mut SimulationSchedulerConfig,
    job_worker_count: usize,
) {
    let worker_count = job_worker_count.max(1);
    let current_preset = scheduler.detect_preset();
    let preset_label = current_preset.map_or("Customizado", scheduler_preset_label);
    egui::ComboBox::from_label("Preset de Simulacao")
        .selected_text(preset_label)
        .show_ui(ui, |ui| {
            for preset in [
                SchedulerPreset::Performance,
                SchedulerPreset::Balanced,
                SchedulerPreset::HighFidelity,
            ] {
                if ui
                    .selectable_label(current_preset == Some(preset), scheduler_preset_label(preset))
                    .clicked()
                {
                    scheduler.apply_preset(preset);
                }
            }
        });

    let auto_workers = (worker_count / 2).max(1);
    ui.add(
        egui::Slider::new(&mut scheduler.background_workers, 0..=worker_count as u32)
            .text("Workers Background")
            .custom_formatter(|value, _| {
                let count = value.round() as u32;
                if count == 0 {
                    format!("Auto ({auto_workers} de {worker_count})")
                } else {
                    format!("{count} de {worker_count}")
                }
            }),
    );

    ui.separator();
    ui.label("Fluidos (Agua)");
    draw_tick_interval_slider(
        ui,
        "Intervalo",
        &mut scheduler.fluid_interval_ticks,
        SCHEDULER_FLUID_INTERVAL_TICKS_MAX,
    );
    ui.add(
        egui::Slider::new(
            &mut scheduler.fluid_substeps_per_tick,
            1..=SCHEDULER_FLUID_SUBSTEPS_PER_TICK_MAX,
        )
        .text("Substeps/passo"),
    );
    draw_tick_interval_slider(
        ui,
        "Auditoria",
        &mut scheduler.fluid_audit_interval_ticks,
        SCHEDULER_FLUID_AUDIT_INTERVAL_TICKS_MAX,
    );

    ui.separator();
    ui.label("Vento (Campo 3D)");
    draw_tick_interval_slider(
        ui,
        "Intervalo",
        &mut scheduler.wind_interval_ticks,
        SCHEDULER_WIND_INTERVAL_TICKS_MAX,
    );
    ui.add(
        egui::Slider::new(
            &mut scheduler.wind_pages_per_tick,
            1..=SCHEDULER_WIND_PAGES_PER_TICK_MAX,
        )
        .text("Paginas/tick"),
    );

    ui.separator();
    ui.label("Mapa de Biomas");
    draw_tick_interval_slider(
        ui,
        "Intervalo",
        &mut scheduler.biome_map_interval_ticks,
        SCHEDULER_BIOME_MAP_INTERVAL_TICKS_MAX,
    );
    ui.add(
        egui::Slider::new(
            &mut scheduler.biome_tiles_per_step,
            1..=SCHEDULER_BIOME_TILES_PER_STEP_MAX,
        )
        .text("Tiles/passo"),
    );

    ui.separator();
    ui.label("Colisores (Fisica)");
    draw_tick_interval_slider(
        ui,
        "Intervalo",
        &mut scheduler.collider_interval_ticks,
        SCHEDULER_COLLIDER_INTERVAL_TICKS_MAX,
    );
    ui.add(
        egui::Slider::new(
            &mut scheduler.collider_dispatch_budget,
            1..=SCHEDULER_COLLIDER_DISPATCH_BUDGET_MAX,
        )
        .text("Chunks/passo"),
    );

    ui.separator();
    ui.label("Hidrologia, Areas Grandes e Tickers");
    draw_tick_interval_slider(
        ui,
        "Hidrologia",
        &mut scheduler.hydrology_interval_ticks,
        SCHEDULER_HYDROLOGY_INTERVAL_TICKS_MAX,
    );
    ui.add(
        egui::Slider::new(
            &mut scheduler.hydrology_settlement_rows_per_band,
            SCHEDULER_HYDROLOGY_ROWS_PER_BAND_MIN..=SCHEDULER_HYDROLOGY_ROWS_PER_BAND_MAX,
        )
        .text("Linhas/banda"),
    );
    draw_tick_interval_slider(
        ui,
        "Areas Grandes (WFC)",
        &mut scheduler.large_areas_interval_ticks,
        SCHEDULER_LARGE_AREAS_INTERVAL_TICKS_MAX,
    );
    draw_tick_interval_slider(
        ui,
        "Tickers de Mundo",
        &mut scheduler.chunk_ticker_interval_ticks,
        SCHEDULER_CHUNK_TICKER_INTERVAL_TICKS_MAX,
    );

    if ui.button("Restaurar Padroes").clicked() {
        *scheduler = SimulationSchedulerConfig::default();
    }
}

fn draw_atmosphere_settings(ui: &mut egui::Ui, config: &mut Config) {
    let settings = &mut config.render_features;
    egui::ComboBox::from_label("Nuvens")
        .selected_text(cloud_mode_label(settings.clouds))
        .show_ui(ui, |ui| {
            for mode in [CloudMode::Off, CloudMode::Simple, CloudMode::Full] {
                ui.selectable_value(&mut settings.clouds, mode, cloud_mode_label(mode));
            }
        });
    egui::ComboBox::from_label("Particulas")
        .selected_text(particle_mode_label(settings.particles))
        .show_ui(ui, |ui| {
            for mode in [ParticleMode::Off, ParticleMode::Low, ParticleMode::Full] {
                ui.selectable_value(&mut settings.particles, mode, particle_mode_label(mode));
            }
        });
    ui.checkbox(&mut settings.ground_fog, "Neblina junto ao chao");
}

fn draw_time_of_day(ui: &mut egui::Ui, day_fraction: f32) -> Option<f32> {
    let mut hour = day_fraction * HOURS_PER_DAY;
    let slider = egui::Slider::new(&mut hour, 0.0..=LAST_SELECTABLE_HOUR)
        .text("Hora do dia")
        .custom_formatter(|hour, _| {
            let minutes = (hour * 60.0).round() as u32;
            format!("{:02}:{:02}", minutes / 60, minutes % 60)
        });
    ui.add(slider)
        .changed()
        .then_some(hour / HOURS_PER_DAY)
}

fn cloud_mode_label(mode: CloudMode) -> &'static str {
    match mode {
        CloudMode::Off => "Desativadas",
        CloudMode::Simple => "Sem sombra no chao",
        CloudMode::Full => "Completas",
    }
}

fn particle_mode_label(mode: ParticleMode) -> &'static str {
    match mode {
        ParticleMode::Off => "Desativadas",
        ParticleMode::Low => "Poucas",
        ParticleMode::Full => "Completas",
    }
}

fn draw_resolution_and_distance_settings(ui: &mut egui::Ui, config: &mut Config) {
    egui::ComboBox::from_label("Escala de Resolucao")
        .selected_text(format!("{}%", config.render_scale_percent))
        .show_ui(ui, |ui| {
            for percent in RENDER_SCALE_STEPS_PERCENT {
                ui.selectable_value(
                    &mut config.render_scale_percent,
                    percent,
                    format!("{percent}%"),
                );
            }
        });

    let current_shadow_distance = config.shadow_distance_setting();
    let largest_shadow_distance = config.radius_vision.min(SHADOW_DISTANCE_CHOICE_MAX);
    let sun_shadows_active = config.render_features.sun_shadows_active();
    ui.add_enabled_ui(sun_shadows_active, |ui| {
        egui::ComboBox::from_label("Distancia de Sombra")
            .selected_text(format!("{current_shadow_distance}"))
            .show_ui(ui, |ui| {
                for chunks in 1..=largest_shadow_distance {
                    if ui
                        .selectable_label(current_shadow_distance == chunks, format!("{chunks}"))
                        .clicked()
                    {
                        config.set_shadow_distance(chunks);
                    }
                }
            });
    });

    egui::ComboBox::from_label("Limite de Visao")
        .selected_text(vision_limit_label(config.vision_limit))
        .show_ui(ui, |ui| {
            for limit in VISION_LIMIT_CHOICES {
                ui.selectable_value(&mut config.vision_limit, limit, vision_limit_label(limit));
            }
        });
    if config.distance_reduced_by_memory() {
        ui.label("Distancia reduzida para caber na memoria da placa.");
    }
}

fn vision_limit_label(limit: u32) -> String {
    if limit == 0 {
        "Sem limite".to_owned()
    } else {
        format!("{limit}")
    }
}

fn gi_quality_label(quality: GiQuality) -> &'static str {
    match quality {
        GiQuality::Full => "Completa",
        GiQuality::Reduced => "Reduzida",
    }
}

fn compute_selector_tile_width(available_width: f32) -> f32 {
    let total_spacing = (SELECTOR_COLUMNS as f32 - 1.0) * SELECTOR_TILE_SPACING;
    ((available_width - total_spacing) / SELECTOR_COLUMNS as f32)
        .floor()
        .max(44.0)
}

fn matches_search_query(query_lower: &str, display_name: &str, full_name: &str, id: u32) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    display_name.to_lowercase().contains(query_lower)
        || full_name.to_lowercase().contains(query_lower)
        || id.to_string().contains(query_lower)
}

fn draw_selector_tile(
    ui: &mut egui::Ui,
    tile_width: f32,
    display_name: &str,
    full_name: &str,
    id: u32,
    is_selected: bool,
    icon_texture_id: Option<egui::TextureId>,
) -> (bool, bool) {
    let (tile_rect, response) = ui.allocate_exact_size(
        egui::vec2(tile_width, SELECTOR_TILE_HEIGHT),
        egui::Sense::click_and_drag(),
    );
    let background_color = if is_selected {
        egui::Color32::from_rgb(56, 78, 108)
    } else if response.hovered() {
        egui::Color32::from_rgb(54, 58, 66)
    } else {
        egui::Color32::from_rgb(36, 39, 46)
    };
    let border_color = if is_selected {
        egui::Color32::from_rgb(245, 194, 72)
    } else if response.hovered() {
        egui::Color32::from_rgb(120, 128, 142)
    } else {
        egui::Color32::from_rgb(62, 66, 76)
    };
    let painter = ui.painter();
    painter.rect_filled(tile_rect, egui::CornerRadius::ZERO, background_color);
    draw_solid_border(painter, tile_rect, border_color, if is_selected { 2.0 } else { 1.0 });

    let icon_size = SELECTOR_ICON_SIZE.min((tile_width - 12.0).max(24.0));
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(tile_rect.center().x, tile_rect.min.y + 8.0 + icon_size * 0.5),
        egui::vec2(icon_size, icon_size),
    );
    if let Some(texture_id) = icon_texture_id {
        painter.image(
            texture_id,
            icon_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else {
        draw_default_mob_icon(painter, icon_rect);
    }

    let max_chars = ((tile_width - 8.0) / 6.2).floor().max(4.0) as usize;
    let label = truncate_tile_label(display_name, max_chars);
    painter.with_clip_rect(tile_rect).text(
        egui::pos2(tile_rect.center().x, tile_rect.max.y - 14.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(11.0),
        egui::Color32::from_rgb(232, 236, 242),
    );

    let clicked = response.clicked();
    let drag_started = response.drag_started();
    response.on_hover_text(format!("{} (ID {})", full_name, id));
    (clicked, drag_started)
}

fn draw_solid_border(
    painter: &egui::Painter,
    rect: egui::Rect,
    color: egui::Color32,
    thickness: f32,
) {
    let top = egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.min.y + thickness));
    let bottom = egui::Rect::from_min_max(egui::pos2(rect.min.x, rect.max.y - thickness), rect.max);
    let left = egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + thickness, rect.max.y));
    let right = egui::Rect::from_min_max(egui::pos2(rect.max.x - thickness, rect.min.y), rect.max);
    painter.rect_filled(top, egui::CornerRadius::ZERO, color);
    painter.rect_filled(bottom, egui::CornerRadius::ZERO, color);
    painter.rect_filled(left, egui::CornerRadius::ZERO, color);
    painter.rect_filled(right, egui::CornerRadius::ZERO, color);
}

fn draw_default_mob_icon(painter: &egui::Painter, rect: egui::Rect) {
    let width = rect.width();
    let height = rect.height();
    let x = rect.min.x;
    let y = rect.min.y;
    painter.rect_filled(
        rect,
        egui::CornerRadius::ZERO,
        egui::Color32::from_rgb(38, 48, 44),
    );
    let body_color = egui::Color32::from_rgb(96, 176, 128);
    let head_color = egui::Color32::from_rgb(118, 202, 150);
    let ear_color = egui::Color32::from_rgb(76, 146, 104);
    let eye_color = egui::Color32::from_rgb(240, 246, 250);
    painter.rect_filled(
        egui::Rect::from_min_size(
            egui::pos2(x + width * 0.24, y + height * 0.14),
            egui::vec2(width * 0.16, height * 0.16),
        ),
        egui::CornerRadius::ZERO,
        ear_color,
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            egui::pos2(x + width * 0.60, y + height * 0.14),
            egui::vec2(width * 0.16, height * 0.16),
        ),
        egui::CornerRadius::ZERO,
        ear_color,
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            egui::pos2(x + width * 0.22, y + height * 0.24),
            egui::vec2(width * 0.56, height * 0.36),
        ),
        egui::CornerRadius::ZERO,
        head_color,
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            egui::pos2(x + width * 0.30, y + height * 0.36),
            egui::vec2(width * 0.12, height * 0.12),
        ),
        egui::CornerRadius::ZERO,
        eye_color,
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            egui::pos2(x + width * 0.58, y + height * 0.36),
            egui::vec2(width * 0.12, height * 0.12),
        ),
        egui::CornerRadius::ZERO,
        eye_color,
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            egui::pos2(x + width * 0.28, y + height * 0.60),
            egui::vec2(width * 0.44, height * 0.26),
        ),
        egui::CornerRadius::ZERO,
        body_color,
    );
}

fn truncate_tile_label(text: &str, max_chars: usize) -> String {
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 3 {
        return text.chars().take(max_chars).collect();
    }
    let mut truncated: String = text.chars().take(max_chars - 3).collect();
    truncated.push_str("...");
    truncated
}

fn world_save_message(status: &WorldSaveStatus) -> Option<String> {
    match status {
        WorldSaveStatus::Ready => None,
        WorldSaveStatus::Recovered => Some("Gravacao anterior recuperada".to_owned()),
        WorldSaveStatus::Saving => Some("Salvando...".to_owned()),
        WorldSaveStatus::Saved => Some("Mundo salvo".to_owned()),
        WorldSaveStatus::RegionUnreadable => {
            Some("Uma parte do mundo nao pode ser lida; o arquivo dela foi mantido".to_owned())
        }
        WorldSaveStatus::Failed(message) => Some(format!("Erro ao salvar: {message}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_selector_modal_and_escape_priority() {
        let mut hud = UiHudState::new();
        assert!(!hud.ui_blocking_input());
        assert!(hud.toggle_selector_modal());
        assert!(hud.selector_open());
        assert!(!hud.mode_active());
        assert!(hud.ui_blocking_input());

        assert!(!hud.toggle_mode());
        assert!(!hud.selector_open());
        assert!(!hud.mode_active());
        assert!(!hud.ui_blocking_input());

        assert!(hud.toggle_mode());
        assert!(hud.mode_active());
        assert!(hud.toggle_selector_modal());
        assert!(hud.selector_open());
        assert!(!hud.mode_active());
    }

    #[test]
    fn opening_the_menu_keeps_custom_values() {
        let mut hud = UiHudState::new();
        hud.toggle_mode();
        let mut config = Config::parse_from_str(
            "[streaming]\nvision=16\ngeneration=22\nunload=23\nshadow_distance=12\nvision_limit=14\n[lighting]\nrender_scale=85\n[lod]\nradius_coarse=24\nradius_coarse_unload=26\n",
            "custom",
        )
        .unwrap();
        let expected = config.clone();
        let context = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let output = context.run(raw_input.clone(), |ctx| {
                let _ = hud.build_menu_window(ctx, &mut config, 0.5, 4);
            });
            shapes = output.shapes;
        }
        assert!(!context.tessellate(shapes, 1.0).is_empty());
        assert_eq!(config, expected);
    }

    #[test]
    fn selector_search_matches_short_full_and_id() {
        assert!(matches_search_query("", "grama", "core:grama", 2));
        assert!(matches_search_query("gram", "grama", "core:grama", 2));
        assert!(matches_search_query("core:", "grama", "core:grama", 2));
        assert!(matches_search_query("2", "grama", "core:grama", 2));
        assert!(!matches_search_query("pedra", "grama", "core:grama", 2));
    }

    #[test]
    fn selector_modal_renders_blocks_and_mobs_headless() {
        let mut hud = UiHudState::new();
        hud.set_selector_open(true);
        let block_names: Vec<String> = (1..=25).map(|id| format!("core:bloco_{id}")).collect();
        let blocks: Vec<SelectorBlockEntry<'_>> = block_names
            .iter()
            .enumerate()
            .map(|(idx, full_name)| SelectorBlockEntry {
                block_id: (idx + 1) as u32,
                full_name,
                display_name: display_item_name(full_name),
                icon_texture_id: egui::TextureId::User(idx as u64),
            })
            .collect();
        let mobs = [
            SelectorMobEntry {
                species_id: 0,
                full_name: "core:herbivore_pilot",
                display_name: "herbivore_pilot",
            },
            SelectorMobEntry {
                species_id: 1,
                full_name: "core:morcego",
                display_name: "morcego",
            },
        ];
        let context = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let _ = context.run(raw_input.clone(), |ctx| {
            let _ = hud.build_selector_modal(ctx, &blocks, &mobs, 1, 0);
        });
        hud.selector_tab = SelectorTab::Mobs;
        let output = context.run(raw_input, |ctx| {
            let _ = hud.build_selector_modal(ctx, &blocks, &mobs, 1, 0);
        });
        let primitives = context.tessellate(output.shapes, 1.0);
        assert!(!primitives.is_empty());
    }
}
