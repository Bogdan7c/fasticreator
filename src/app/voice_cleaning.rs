//! Ход очистки голоса глазами окна.
use super::EditorApp;
use crate::state::voice::VoiceCleaningView;
use crate::ui::notices;
use media_engine::cleaning::CleaningProgress;

impl EditorApp {
    /// Обновляет сведения об очистке выбранных клипов: о других в окне не говорится.
    pub(super) fn follow_voice_cleaning(&mut self, context: &egui::Context) {
        let selected = self.state.selection().clips().iter();
        let views = selected.filter_map(|clip| {
            let view = match self.playback.cleaning_progress(*clip)? {
                CleaningProgress::Working(share) => VoiceCleaningView::Working(share),
                CleaningProgress::Failed(error) => {
                    VoiceCleaningView::Failed(notices::engine_error_text(&error))
                }
                CleaningProgress::Ready => return None,
            };
            Some((*clip, view))
        });
        self.state.voice_cleaning = views.collect();
        let mut shown = self.state.voice_cleaning.values();
        if shown.any(|view| matches!(view, VoiceCleaningView::Working(_))) {
            context.request_repaint_after(self.config.background.cleaning_interval);
        }
    }
}
