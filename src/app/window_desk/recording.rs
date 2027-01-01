//! Запись голоса глазами чужих программ: просят её тем же окном, что и показ, и кончается просьба той же кнопкой, что под рукой.
//!
//! Микрофон личный. Поэтому программа ничего не пишет за спиной: идёт запись в открытом окне, с отсчётом и подписью, кто её начал, и человек обрывает её в любой миг. Свёрнутое
//! или закрытое другими окно отказывает: кадры ему система может и давать, а человек отсчёта не увидит. Свернули посреди записи — она идёт, а знак о ней остаётся в заголовке окна. Начатое человеком программа не трогает.
use super::super::{
    EditorApp,
    voice_recording::{StartedBy, VoiceRecording},
};
use crate::{
    engine::to_project_time,
    session::{
        project::Asker,
        window::{busy_with, moment},
    },
    state::voice::{MicrophoneSound, PEAKS_PER_SECOND, VoiceStage, VoiceView},
    ui::notices,
};
use egui::Context;
use kernel::reasons;
use media_engine::recording::LostSound;
use protocol::{
    Refusal, RefusalCode,
    window::{VoiceRecordingStage, VoiceRecordingState, WindowBusy},
};

/// По такой доле секунды судят о громкости: короче — столбик пустеет между слогами. Не настройка: это измерение, а не вкус.
const LEVEL_OVER: usize = PEAKS_PER_SECOND as usize / 10;

impl EditorApp {
    /// Начинает запись от имени программы. Всё, чего человек не увидел бы или не смог бы остановить, — отказ.
    pub(super) fn record_wanted(&mut self, by: &Asker, context: &Context) -> Result<(), Refusal> {
        if self.is_out_of_sight(context) {
            let hidden = Refusal::new(RefusalCode::Unavailable);
            return Err(hidden.because(reasons::WINDOW_HIDDEN));
        }
        self.wait_for_person(context)?;
        // Открытое поверх окно забирает клавиши и закрывает кнопку: запись под ним тут же и кончилась бы.
        if self.modal_blocks_editor_input() {
            return Err(busy_with(WindowBusy::Question));
        }
        self.check_place(by)?;
        // Отключить коннектор могли, пока просьба ждала.
        let gone = || Refusal::new(RefusalCode::Forbidden).because(reasons::NOT_ADMITTED);
        let connector = self.door.connector_of(by.client).ok_or_else(gone)?;
        if self.voice_folders().is_none() {
            let nowhere = Refusal::new(RefusalCode::Unavailable);
            return Err(nowhere.because(reasons::VOICE_NO_PLACE));
        }
        // Запись идёт минутами после ответа. Права сверяют здесь, пока просьба ждала окна, и дальше — каждый кадр и перед дублем.
        let unasked = || Refusal::new(RefusalCode::Forbidden).because(reasons::NOT_GRANTED);
        let allowed = by.allowed.clone().ok_or_else(unasked)?;
        if let Some(refusal) = self.controller.host().lapse_of(&allowed) {
            return Err(refusal);
        }
        self.start_voice_recording(StartedBy::Program {
            connector: connector.id,
            allowed,
            watched: self.door.watch_closely(),
        });
        if self.voice.is_none() {
            // Прошлая запись ещё не отпустила микрофон.
            return Err(busy_with(WindowBusy::VoiceRecording));
        }
        self.state
            .notify(notices::recording_started_by(&connector.name));
        Ok(())
    }

    /// Заканчивает запись, которую начала эта же программа, как её закончила бы кнопка: во время отсчёта — отменяет, потом — ставит дубль. Чужую, человека или другой программы, не
    /// трогает.
    pub(super) fn stop_recording_wanted(&mut self, by: &Asker) -> Result<(), Refusal> {
        let Some(started_by) = self.voice.as_ref().map(VoiceRecording::started_by) else {
            return Ok(());
        };
        let own = self.door.connector_of(by.client);
        let is_own = own.is_some_and(|own| started_by.is_program(&own.id));
        if !is_own {
            return Err(busy_with(WindowBusy::VoiceRecording));
        }
        self.wind_up_voice_recording();
        Ok(())
    }

    /// Кладёт на стол окна, как идёт запись. Новостью это не становится: громкость меняется каждый кадр.
    pub(super) fn tell_voice(&self) {
        let now = self.state.voice.as_ref();
        self.window_teller.desk.tell_voice(VoiceRecordingState {
            is_microphone_open: self.state.microphone_is_open,
            last: self.voice_end.clone(),
            lost: told_lost(now.map_or(self.voice_lost, |voice| voice.lost)),
            ..now.map(told).unwrap_or_default()
        });
    }
}

fn told_lost(lost: LostSound) -> Option<String> {
    (!lost.is_none()).then(|| moment(to_project_time(lost.whole())))
}

fn told(voice: &VoiceView) -> VoiceRecordingState {
    let stage = match voice.stage {
        VoiceStage::Preparing => VoiceRecordingStage::Preparing,
        VoiceStage::Counting(_) => VoiceRecordingStage::Counting,
        VoiceStage::Recording(_) => VoiceRecordingStage::Recording,
        VoiceStage::Saving => VoiceRecordingStage::Saving,
    };
    let latest = voice.peaks.iter().rev().take(LEVEL_OVER);
    VoiceRecordingState {
        stage,
        starts_in: match voice.stage {
            VoiceStage::Counting(seconds) => Some(seconds),
            _ => None,
        },
        from: Some(moment(voice.start)),
        length: Some(moment(voice.elapsed)),
        level: latest.copied().reduce(f32::max),
        is_silent: voice.stage == VoiceStage::Recording(MicrophoneSound::Missing),
        ..VoiceRecordingState::default()
    }
}
