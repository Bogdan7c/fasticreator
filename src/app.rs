//! Владелец интерфейса: собирает панели и хранит состояние.

use eframe::egui::{
    CentralPanel, Color32, CornerRadius, Frame, Margin, Panel, Shadow, Stroke, Visuals,
};

use crate::backend::{StubBackend, EditorBackend};
use crate::config::AppConfig;
use crate::state::UiState;
use crate::ui::{inspector, left_library, preview, status_bar, timeline, top_bar};
use crate::widgets::chrome::{panel_frame, panel_frame_with_margin};

pub struct EditorApp {
    config: AppConfig,
    state: UiState,
    backend: Box<dyn EditorBackend>,
}

impl EditorApp {
    pub fn new(config: AppConfig) -> Self {
        let name = config.copy.project_name.clone();
        Self {
            config,
            state: UiState::with_project_name(name),
            backend: Box::new(StubBackend::new()),
        }
    }
    #[allow(dead_code)]
    pub fn attach_backend(&mut self, new: Box<dyn EditorBackend>) {
        self.backend = new;
    }
    fn apply_theme(&self, ui: &mut eframe::egui::Ui) {
        let mut visuals = Visuals::dark();
        visuals.panel_fill = self.config.theme.panel_bg;
        visuals.window_fill = self.config.theme.panel_bg;
        visuals.extreme_bg_color = self.config.theme.window_bg;
        visuals.faint_bg_color = Color32::from_rgb(32, 32, 36);
        visuals.override_text_color = Some(self.config.theme.text_primary);
        visuals.hyperlink_color = self.config.theme.accent;
        visuals.selection.bg_fill = Color32::from_rgb(0, 90, 92);
        visuals.selection.stroke = Stroke::new(1.0, self.config.theme.accent);
        visuals.window_shadow = Shadow::NONE;
        visuals.popup_shadow = Shadow::NONE;
        visuals.window_stroke = Stroke::NONE;
        visuals.window_corner_radius = CornerRadius::ZERO;
        visuals.widgets.noninteractive.bg_fill = self.config.theme.panel_bg;
        visuals.widgets.noninteractive.weak_bg_fill = self.config.theme.panel_bg;
        visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
        visuals.widgets.noninteractive.fg_stroke =
            Stroke::new(1.0, self.config.theme.text_secondary);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(40, 40, 44);
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(40, 40, 44);
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.config.theme.text_primary);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(4);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(52, 52, 56);
        visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(52, 52, 56);
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(4);
        visuals.widgets.active.bg_fill = Color32::from_rgb(60, 60, 64);
        visuals.widgets.active.weak_bg_fill = Color32::from_rgb(60, 60, 64);
        visuals.widgets.active.bg_stroke = Stroke::NONE;
        visuals.widgets.active.corner_radius = CornerRadius::same(4);
        visuals.slider_trailing_fill = true;
        ui.ctx().set_visuals(visuals);
        {
            let style = ui.style_mut();
            style.spacing.item_spacing = eframe::egui::vec2(6.0, 4.0);
            style.spacing.button_padding = eframe::egui::vec2(8.0, 4.0);
            style.spacing.window_margin = Margin::ZERO;
            style.spacing.menu_margin = Margin::same(4);
        }
    }
}

impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        self.apply_theme(ui);
        let frame_time = ui.input(|input| input.time);
        let media_duration = self
            .backend
            .project()
            .active_media_duration()
            .unwrap_or(0.0);
        if self
            .state
            .tick_playback(frame_time, media_duration)
        {
            ui.ctx().request_repaint();
        }
        Panel::top("top_bar")
            .exact_size(self.config.layout.top_bar_height)
            .frame(panel_frame_with_margin(
                self.config.theme.panel_bg,
                Margin::ZERO,
            ))
            .show(ui, |ui| {
                top_bar::show(ui, &mut self.state, &self.config);
            });
        // Служебную полосу регистрируем раньше таймлайна, чтобы она легла ниже него.
        Panel::bottom("status_bar")
            .exact_size(self.config.layout.status_bar_height)
            .frame(panel_frame(self.config.theme.window_bg))
            .show(ui, |ui| {
                status_bar::show(
                    ui,
                    &self.state,
                    &self.config,
                    self.backend.project(),
                );
            });
        Panel::bottom("timeline")
            .exact_size(self.config.layout.timeline_height)
            .frame(panel_frame(self.config.theme.timeline_bg))
            .show(ui, |ui| {
                timeline::show(
                    ui,
                    &mut self.state,
                    &self.config,
                    self.backend.project_mut(),
                );
            });
        Panel::left("library")
            .resizable(true)
            .default_size(self.config.layout.left_width)
            .frame(panel_frame(self.config.theme.panel_bg))
            .show(ui, |ui| {
                left_library::show(ui, &mut self.state, &self.config);
            });
        Panel::right("inspector")
            .resizable(true)
            .default_size(self.config.layout.right_width)
            .frame(panel_frame(self.config.theme.panel_bg))
            .show(ui, |ui| {
                // Инспектор крутит стиль выбранного клипа через изменяемый проект.
                let style = self
                    .state
                    .selected_clip
                    .and_then(|selection| {
                        self.backend
                            .project_mut()
                            .clip_at_mut(selection)
                            .map(|clip| &mut clip.style)
                    });
                inspector::show(ui, &mut self.state, &self.config, style);
            });
        CentralPanel::default()
            .frame(Frame::new().fill(self.config.theme.window_bg))
            .show(ui, |ui| {
                // Превью читает стиль того же выбранного клипа без мутации.
                let selected_clip = self
                    .state
                    .selected_clip
                    .and_then(|selection| self.backend.project().clip_at(selection));
                preview::show(
                    ui,
                    &mut self.state,
                    &self.config,
                    selected_clip,
                    media_duration,
                );
            });
    }
}
