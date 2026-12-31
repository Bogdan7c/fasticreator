//! Ход очистки голоса глазами окна. Чистит служба `voice.clean`, а здесь спрашивают её память.
use super::EditorApp;
use crate::{
    engine::voice_cleaning::{voice_to_clean, voices_to_clean},
    model::{ids::ClipId, time::Time},
    refusal_words::work_refusal_text,
    session::services::media::clean_voices::CleaningProgress,
    state::voice::VoiceCleaningView,
};
use protocol::Refusal;

/// Голоса под плейхедом, которые пока звучат как записаны.
#[derive(Default)]
pub(super) struct NoisyVoices {
    /// Хоть один ещё станет чистым: его чистят или вот-вот начнут.
    pub is_awaited: bool,
    /// Какие не вышли и почему. Сама служба за них больше не возьмётся, и ждать их незачем.
    pub failed: Vec<(ClipId, Refusal)>,
}

impl EditorApp {
    pub(super) fn noisy_voices(&self) -> NoisyVoices {
        let mut noisy = NoisyVoices::default();
        let heard = self.playback.voices_heard();
        if heard.is_empty() {
            return noisy;
        }
        let document = self.controller.document();
        let (voices, lost) = (self.engine_ports.voices(), self.save.unresolved_sources());
        let here: Vec<_> = heard
            .iter()
            .map(|clip| voice_to_clean(document, *clip, Time::ZERO))
            .collect();
        // Голоса внутри графики ищут по всему документу: они есть не всегда, а обход дорог.
        let inside = match here.contains(&None) {
            true => voices_to_clean(document, Time::ZERO),
            false => Vec::new(),
        };
        let inside = inside.into_iter().filter(|need| heard.contains(&need.clip));
        for need in here.into_iter().flatten().chain(inside) {
            // Файла нет: чистить нечего, и о пропаже говорят отдельно.
            let is_lost = lost.iter().any(|media| {
                let source = document.media_source(*media);
                source.and_then(|source| source.asset_path()) == need.voice.source.to_str()
            });
            match voices.progress(&need) {
                CleaningProgress::Working(_) => noisy.is_awaited |= !is_lost,
                CleaningProgress::Ready => {}
                CleaningProgress::Failed(refusal) => {
                    if !noisy.failed.iter().any(|(clip, _)| *clip == need.clip) {
                        noisy.failed.push((need.clip, refusal));
                    }
                }
            }
        }
        noisy
    }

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
