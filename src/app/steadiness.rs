//! Ход стабилизации глазами окна.
use super::EditorApp;
use crate::{
    state::steadiness::{Holding, SteadyView},
    ui::notices,
};
use media_engine::steady::SteadyProgress;

impl EditorApp {
    /// Обновляет сведения о выделенном клипе: о других в окне не говорится.
    pub(super) fn follow_steadiness(&mut self, context: &egui::Context) {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let order = selected.and_then(|clip| document.steady_order_of(clip.id()));
        let progress = order.and_then(|order| self.playback.steady_progress(document, &order));
        self.state.steady = match progress {
            None => SteadyView::Absent,
            Some(SteadyProgress::Working(share)) => {
                context.request_repaint_after(self.config.background.tracking_interval);
                SteadyView::Working(share)
            }
            Some(SteadyProgress::Ready(steadied)) => SteadyView::Ready {
                zoom: steadied.zoom() as f32,
                holding: Holding::of(steadied.hold_zoom()),
                unseen: (steadied.unseen() * 100.0).round() as f32,
            },
            Some(SteadyProgress::Failed(error)) => {
                SteadyView::Failed(notices::steady_error_text(&error))
            }
        };
    }
}

#[cfg(test)]
#[path = "steadiness_tests.rs"]
mod tests;
