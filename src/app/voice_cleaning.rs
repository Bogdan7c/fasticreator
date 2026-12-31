//! Ход очистки голоса глазами окна. Чистит служба `voice.clean`, а здесь спрашивают её память.
use super::{EditorApp, window_controller::SeenVersion};
use crate::{
    engine::voice_cleaning::{VoiceToClean, voice_to_clean, voices_to_clean},
    model::{ids::ClipId, project::Project, time::Time},
    refusal_words::work_refusal_text,
    session::services::media::clean_voices::CleaningProgress,
    state::voice::VoiceCleaningView,
};
use media_engine::{
    time::MediaTime,
    timeline::{Timeline, VoiceMap},
};
use protocol::Refusal;
use std::{collections::HashMap, sync::Arc};

/// Голоса под плейхедом, которые пока звучат как записаны.
#[derive(Default)]
pub(super) struct NoisyVoices {
    /// Хоть один ещё станет чистым: его чистят или вот-вот начнут.
    pub is_awaited: bool,
    /// Какие не вышли и почему. Сама служба за них больше не возьмётся, и ждать их незачем.
    pub failed: Vec<(ClipId, Refusal)>,
}

/// Голоса монтажа на экране, которые велено чистить: где они звучат и что для этого нужно. Составляют заново, только когда монтаж пересобрали или документ поправили: под каждым
/// кадром проигрывания обходить их незачем.
#[derive(Default)]
pub(super) struct VoicesOnMontage {
    /// Для какого монтажа и какой версии документа это верно.
    basis: Option<(Arc<Timeline>, SeenVersion)>,
    map: VoiceMap,
    needs: HashMap<ClipId, VoiceToClean>,
}

impl VoicesOnMontage {
    fn follow(&mut self, montage: &Arc<Timeline>, version: SeenVersion, document: &Project) {
        let known = self.basis.as_ref();
        if known.is_some_and(|(own, seen)| Arc::ptr_eq(own, montage) && *seen == version) {
            return;
        }
        if known.is_none_or(|(own, _)| !Arc::ptr_eq(own, montage)) {
            self.map = VoiceMap::of(montage);
        }
        self.basis = Some((montage.clone(), version));
        self.needs = if self.map.is_empty() {
            HashMap::new()
        } else {
            let needs = voices_to_clean(document, Time::ZERO).into_iter();
            needs.map(|need| (need.clip, need)).collect()
        };
    }

    /// Что нужно голосам, которые звучат в этот момент.
    fn at(&self, moment: MediaTime) -> impl Iterator<Item = &VoiceToClean> {
        let clips = self.map.at(moment).into_iter();
        clips.filter_map(|clip| self.needs.get(&ClipId::from_value(clip)))
    }
}

impl EditorApp {
    pub(super) fn noisy_voices(&mut self) -> NoisyVoices {
        let mut noisy = NoisyVoices::default();
        let Some(montage) = self.playback.built_montage() else {
            return noisy;
        };
        let document = self.controller.document();
        let version = self.controller.seen_version();
        self.voices_on_montage.follow(montage, version, document);
        let (voices, lost) = (self.engine_ports.voices(), self.save.unresolved_sources());
        for need in self.voices_on_montage.at(self.playback.position()) {
            match voices.progress(need) {
                // Файла нет: чистить нечего, и о пропаже говорят отдельно.
                CleaningProgress::Working(_) => {
                    noisy.is_awaited |= !lost.iter().any(|media| {
                        let source = document.media_source(*media);
                        source.and_then(|own| own.asset_path()) == need.voice.source.to_str()
                    });
                }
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
