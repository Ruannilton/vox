use tracing::info;

use crate::config::{
    AoMode, DirectLightMode, GiMode, LightingMode, RenderFeatureSettings, RenderQualityPreset,
    ShadowMode,
};

const UI_HUD_FPS_SAMPLE_COUNT: usize = 60;

pub struct UiHudMetrics<'a> {
    pub loaded_count: u32,
    pub visible_count: u32,
    pub selected_block: u32,
    pub selected_block_name: Option<&'a str>,
    pub gpu_milliseconds: Option<f64>,
    pub ui_overflowed: bool,
    pub heavy_queue_overflowed: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UiMenuActions {
    pub save_requested: bool,
    pub resume_requested: bool,
    pub exit_requested: bool,
}

pub struct UiHudState {
    mode_active: bool,
    metrics_visible: bool,
    save_status: Option<String>,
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
            metrics_visible: false,
            save_status: None,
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
    }

    pub fn set_save_status(&mut self, message: String) {
        self.save_status = Some(message);
    }

    pub fn mode_active(&self) -> bool {
        self.mode_active
    }

    pub fn toggle_mode(&mut self) -> bool {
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
                    });
            });
    }

    pub fn build_menu_window(
        &self,
        egui_ctx: &egui::Context,
        settings: &mut RenderFeatureSettings,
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
                let current_preset = settings.detect_preset();
                let preset_label = match current_preset {
                    Some(RenderQualityPreset::Unlit) => "Unlit",
                    Some(RenderQualityPreset::Low) => "Baixo",
                    Some(RenderQualityPreset::Medium) => "Medio",
                    Some(RenderQualityPreset::High) => "Alto",
                    Some(RenderQualityPreset::Ultra) => "Ultra",
                    None => "Customizado",
                };
                egui::ComboBox::from_label("Preset")
                    .selected_text(preset_label)
                    .show_ui(ui, |ui| {
                        let options = [
                            (RenderQualityPreset::Unlit, "Unlit"),
                            (RenderQualityPreset::Low, "Baixo"),
                            (RenderQualityPreset::Medium, "Medio"),
                            (RenderQualityPreset::High, "Alto"),
                            (RenderQualityPreset::Ultra, "Ultra"),
                        ];
                        for (preset, label) in options {
                            if ui
                                .selectable_label(current_preset == Some(preset), label)
                                .clicked()
                            {
                                *settings = RenderFeatureSettings::from_preset(preset);
                            }
                        }
                    });

                ui.separator();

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
                if ui.button("Salvar no vox.ini").clicked() {
                    actions.save_requested = true;
                }
                if let Some(status) = &self.save_status {
                    ui.label(status);
                }
                ui.separator();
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

    fn fps_average(&self) -> f64 {
        if self.fps_sample_count < UI_HUD_FPS_SAMPLE_COUNT {
            return 0.0;
        }
        let total: f64 = self.fps_samples.iter().sum();
        total / (self.fps_sample_count as f64)
    }
}
