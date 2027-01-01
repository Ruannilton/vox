use gpui_kit::{Context, PromptButton, PromptLevel, Window};

use crate::ui::app_shell::{StudioTab, VoxModStudioApp};

const SAVE_ANSWER: usize = 0;
const DISCARD_ANSWER: usize = 1;

const TABS: [(StudioTab, &str); 11] = [
    (StudioTab::Blocks, "Blocos"),
    (StudioTab::Biomes, "Biomas"),
    (StudioTab::Structures, "Estruturas"),
    (StudioTab::Vegetation, "Vegetação"),
    (StudioTab::Ores, "Minérios"),
    (StudioTab::Mobs, "Mobs"),
    (StudioTab::Audio, "Áudio"),
    (StudioTab::Ecs, "ECS"),
    (StudioTab::Scripts, "Scripts"),
    (StudioTab::WorldgenGraphs, "Grafos"),
    (StudioTab::Manifest, "Manifesto"),
];

impl VoxModStudioApp {
    pub(crate) fn watch_window_close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            app.update(cx, |app, cx| app.request_close(window, cx))
                .unwrap_or(true)
        });
    }

    pub(crate) fn any_tab_dirty(&self) -> bool {
        TABS.iter().any(|(tab, _)| self.is_tab_dirty(*tab))
    }

    fn has_unsaved_changes(&self) -> bool {
        self.project.dirty || self.unsaved_memory_items || self.any_tab_dirty()
    }

    fn unsaved_changes_detail(&self) -> String {
        let dirty_tabs: Vec<&str> = TABS
            .iter()
            .filter(|(tab, _)| self.is_tab_dirty(*tab))
            .map(|(_, label)| *label)
            .collect();
        if dirty_tabs.is_empty() {
            "As alterações que não forem salvas serão perdidas.".to_string()
        } else {
            format!(
                "Alterações pendentes em: {}. O que não for salvo será perdido.",
                dirty_tabs.join(", ")
            )
        }
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.has_unsaved_changes() {
            return true;
        }
        if self.close_prompt_open {
            return false;
        }
        self.close_prompt_open = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            "Há alterações não salvas",
            Some(&self.unsaved_changes_detail()),
            &[
                PromptButton::ok("Salvar"),
                PromptButton::new("Fechar sem salvar"),
                PromptButton::cancel("Cancelar"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.close_prompt_open = false;
                match answer {
                    Ok(SAVE_ANSWER) => this.save_and_close(window, cx),
                    Ok(DISCARD_ANSWER) => window.remove_window(),
                    _ => {}
                }
            });
        })
        .detach();
        false
    }

    fn save_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(directory) = self
            .project
            .source_path
            .clone()
            .filter(|path| path.is_dir())
        {
            if self.save_project_to_directory(&directory, window, cx) {
                window.remove_window();
            }
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            if let Some(handle) = rfd::AsyncFileDialog::new().pick_folder().await {
                let directory = handle.path().to_path_buf();
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.save_project_to_directory(&directory, window, cx) {
                        window.remove_window();
                    }
                });
            }
        })
        .detach();
    }
}
