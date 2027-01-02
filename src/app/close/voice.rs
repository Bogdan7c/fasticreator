//! Кончен ли голос для окна, которое закрывают. Решает это одно место, и спрашивают его перед каждым шагом закрытия: «файл дописан» — ещё не конец, пока дубль не стоит на монтаже, а о пропаже
//! никто не прочёл.
use crate::{
    app::{EditorApp, voice_recording::VoiceRecording},
    editor::EditorAction,
};

/// Что с голосом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum VoiceAtClosing {
    /// Сказанное стоит в проекте, или его не было вовсе. Или человек согласился его потерять.
    Over,
    /// Диск ещё пишет, или устройство ещё слышит.
    Underway,
    /// Случилась беда, а человек её слов не видел: окно остаётся.
    Untold,
}

impl EditorApp {
    /// Ставит готовое на место и отвечает, можно ли закрываться.
    pub(super) fn voice_at_closing(&mut self) -> VoiceAtClosing {
        let mut leaving = self.leaving_voices.iter();
        if self.controller.gesture_active() && leaving.any(VoiceRecording::awaits_its_place) {
            // Рука ещё держит ползунок, а кадра, в котором она его отпустит, у этого окна может и не быть.
            self.apply_actions(vec![EditorAction::CommitGesture]);
        }
        self.follow_leaving_voices();
        if self.has_unseen_voice_trouble() {
            VoiceAtClosing::Untold
        } else if self.voices().any(VoiceRecording::holds_closing) {
            VoiceAtClosing::Underway
        } else {
            VoiceAtClosing::Over
        }
    }

    /// Человек закрывает окно, зная, что сказанное ещё не записано. Согласие живёт, пока окно закрывают: [`Self::takes_voice_back`].
    pub(super) fn gives_voice_up(&mut self) {
        let runs = self.voice.iter_mut().chain(&mut self.leaving_voices);
        runs.for_each(VoiceRecording::is_given_up);
    }

    /// Закрывать передумали — значит, и терять недописанное. В следующий раз об этом спросят снова.
    pub(super) fn takes_voice_back(&mut self) {
        let runs = self.voice.iter_mut().chain(&mut self.leaving_voices);
        runs.for_each(VoiceRecording::is_taken_back);
    }
}
