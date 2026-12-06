use tracing::info;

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

pub struct UiHudState {
    mode_active: bool,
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
            fps_samples: [0.0; UI_HUD_FPS_SAMPLE_COUNT],
            fps_sample_count: 0,
            fps_sample_position: 0,
        }
    }

    pub fn mode_active(&self) -> bool {
        self.mode_active
    }

    pub fn toggle_mode(&mut self) -> bool {
        self.mode_active = !self.mode_active;
        info!(
            "VS-25: modo UI {}",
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

    fn fps_average(&self) -> f64 {
        if self.fps_sample_count < UI_HUD_FPS_SAMPLE_COUNT {
            return 0.0;
        }
        let total: f64 = self.fps_samples.iter().sum();
        total / (self.fps_sample_count as f64)
    }
}
