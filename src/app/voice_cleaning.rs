//! Ход очистки голоса глазами окна. Чистит служба `voice.clean`, а здесь спрашивают её память.
use super::EditorApp;
use crate::{
    engine::voice_cleaning::voice_to_clean, model::time::Time, refusal_words::work_refusal_text,
    session::services::media::clean_voices::CleaningProgress, state::voice::VoiceCleaningView,
};

impl EditorApp {
    /// Обновляет сведения об очистке выбранных клипов: о других в окне не говорится. Будит окно ядро: о доле своих работ оно рассказывает само.
    pub(super) fn follow_voice_cleaning(&mut self) {
        let document = self.controller.document();
        let voices = self.engine_ports.voices();
        let lost = self.save.unresolved_sources();
        let selected = self.state.selection().clips().iter();
        let views = selected.filter_map(|clip| {
            let need = voice_to_clean(document, *clip, Time::ZERO)?;
            // О пропаже файла скажет библиотека: чистить там нечего.
            let media = document.clip(*clip)?.media_source()?;
            if lost.contains(&media) {
                return None;
            }
            let view = match voices.progress(&need) {
                CleaningProgress::Working(share) => VoiceCleaningView::Working(share),
                CleaningProgress::Failed(refusal) => {
                    let name = need.voice.source.file_name();
                    let name = name.map(|name| name.to_string_lossy());
                    VoiceCleaningView::Failed(work_refusal_text(&refusal, name.as_deref()))
                }
                CleaningProgress::Ready => return None,
            };
            Some((*clip, view))
        });
        let views = views.collect();
        self.state.voice_cleaning = views;
    }
}
