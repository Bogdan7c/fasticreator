//! Ход счёта накидок глазами окна.
use super::EditorApp;
use crate::{state::track_tool::VeilView, ui::notices};
use media_engine::veils::VeilProgress;

impl EditorApp {
    /// Обновляет сведения о накидке выделенного клипа: о других в окне не говорится.
    pub(super) fn follow_veils(&mut self, context: &egui::Context) {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let progress = selected.and_then(|clip| self.playback.veil_progress(clip.id()));
        self.state.track_tool.veil = match progress {
            None | Some(VeilProgress::Ready) => VeilView::Settled,
            Some(VeilProgress::Working(share)) => {
                context.request_repaint_after(self.config.background.tracking_interval);
                VeilView::Working(share)
            }
            Some(VeilProgress::Failed(error)) => VeilView::Failed(notices::veil_error_text(&error)),
        };
    }
}
