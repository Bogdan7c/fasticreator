//! Монтаж по тексту: вырезать, вернуть и исправить выделенные слова.
use super::EditorApp;
use crate::{
    editor::{EditorAction, EditorCommand},
    library::LibraryTab,
    model::{
        ids::TrackId,
        project::{GapPolicy, Track},
        sound_care::SoundRole,
    },
    state::{
        EditorInputZone,
        player::TransportAction,
        speech_selection::{SelectedWords, WordSpan},
        transcript::MusicOnMontage,
    },
    ui::{left_library::SpeechCorrection, notices},
};

impl EditorApp {
    /// Выделенные слова, если последний щелчок был в них: к ним относится Delete.
    pub(super) fn selected_speech(&self) -> Option<SelectedWords<'_>> {
        let is_here = self.state.input_zone() == EditorInputZone::Library
            && self.state.library.tab == LibraryTab::Subtitles;
        is_here.then(|| self.speech_words()).flatten()
    }

    fn speech_words(&self) -> Option<SelectedWords<'_>> {
        let lines = &self.state.transcript.lines;
        self.state.speech_selection.words(lines)
    }

    fn music_tracks(&self) -> impl Iterator<Item = TrackId> + '_ {
        let automation = self.sound.automation();
        let tracks = self.controller.document().tracks().iter().map(Track::id);
        tracks.filter(|track| automation.role(*track) == Some(SoundRole::Music))
    }

    pub(super) fn music_on_montage(&self) -> MusicOnMontage {
        match self.music_tracks().next() {
            Some(_) => MusicOnMontage::Present {
                is_kept: self.workspace.settings().keep_music,
            },
            None => MusicOnMontage::Absent,
        }
    }

    /// Дорожки, которые правка по тексту не трогает.
    pub(super) fn spared_tracks(&self) -> Vec<TrackId> {
        if self.workspace.settings().keep_music {
            self.music_tracks().collect()
        } else {
            Vec::new()
        }
    }

    /// Слова от одного до другого в нынешнем тексте. `None` — их там больше нет.
    pub(super) fn words_of(&self, span: WordSpan) -> Option<SelectedWords<'_>> {
        SelectedWords::find(&self.state.transcript.lines, span)
    }

    pub(super) fn cut_speech(&mut self) {
        if let Some(span) = self.state.speech_selection.span() {
            self.cut_words(span);
        }
    }

    pub(super) fn cut_words(&mut self, span: WordSpan) {
        let Some(words) = self.words_of(span) else {
            return;
        };
        let document = self.controller.document();
        let rate = document.settings().frame_rate();
        let Some(range) = words.cut_range(rate, document.content_duration()) else {
            self.state.notify(notices::WORDS_ALREADY_CUT);
            return;
        };
        if self.remove_range(range, GapPolicy::Close, self.spared_tracks()) {
            self.state.speech_selection.clear();
        }
    }

    pub(super) fn restore_speech(&mut self) {
        let Some(words) = self.speech_words() else {
            return;
        };
        let rate = self.controller.document().settings().frame_rate();
        let places = words.cut_places(rate);
        let start = words.start();
        if places.is_empty() {
            return;
        }
        let spared = self.spared_tracks();
        let restore = EditorCommand::RestoreCuts { places, spared };
        if self.changed_by(restore).is_none() {
            return;
        }
        self.state.speech_selection.clear();
        if let Some(start) = start {
            self.apply_transport_action(TransportAction::Seek(start));
        }
    }

    pub(super) fn fix_speech(&mut self, correction: SpeechCorrection) {
        let SpeechCorrection { media, fix, heard } = correction;
        let fix = EditorCommand::FixSpeech { media, fix, heard };
        self.apply_actions(vec![EditorAction::Command(fix)]);
        // Прежнего слова больше нет: выделять нечего.
        self.state.speech_selection.clear();
    }
}
