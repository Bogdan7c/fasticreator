//! Запись голоса глазами чужих программ: просят её тем же окном, что и показ, и кончается просьба той же кнопкой, что под рукой.
//!
//! Микрофон личный. Поэтому программа ничего не пишет за спиной: идёт запись в открытом окне, с отсчётом и подписью, кто её начал, и человек обрывает её в любой миг. Свёрнутое
//! или закрытое другими окно отказывает. Угадывать этого не надо, доказывает кадр: сперва рисуют подпись, кто просит, и микрофон включают, только когда она побывала на экране
//! (`app::seen_sign`). Не побывала за срок из настроек — просьбе отказано, а микрофон так и не включали. Запись рукой этого не ждёт: человек и так смотрит в окно. Свернули посреди записи — она идёт, а знак о ней остаётся в заголовке окна. Начатое человеком программа не трогает.
use super::super::{EditorApp, SignNumber, voice_recording::StartedBy};
use crate::{
    engine::to_project_time,
    session::{
        door::Connector,
        project::{Asker, Reply},
        window::{WindowWish, busy_with, moment},
    },
    state::voice::{MicrophoneSound, PEAKS_PER_SECOND, VoiceStage, VoiceView},
    ui::notices,
};
use egui::Context;
use kernel::{Warrant, reasons};
use media_engine::recording::LostSound;
use protocol::{
    Refusal, RefusalCode,
    window::{
        RecordVoice, VoiceRecordingEnd, VoiceRecordingStage, VoiceRecordingState, WindowBusy,
    },
};

/// По такой доле секунды судят о громкости: короче — столбик пустеет между слогами. Не настройка: это измерение, а не вкус.
const LEVEL_OVER: usize = PEAKS_PER_SECOND as usize / 10;

/// Просьба о записи, пока подпись о ней не видели.
pub(in crate::app) struct AskedVoice {
    record: RecordVoice,
    by: Asker,
    /// Имя коннектора.
    name: String,
    answer: Reply,
    sign: SignNumber,
    is_seen: bool,
}

impl EditorApp {
    /// Подписывает на экране, кто сейчас включит микрофон. Включат его, когда подпись увидят: [`follow_asked_voice`](Self::follow_asked_voice).
    pub(in crate::app) fn announce_recording(
        &mut self,
        record: RecordVoice,
        by: Asker,
        answer: Reply,
        context: &Context,
    ) {
        // Просьба ждала окна дольше срока: программе уже отказали.
        if answer.is_given_up() {
            return;
        }
        self.follow_others();
        let project = self.controller.check_project(by.project);
        let name = match project.and_then(|()| self.may_record(&by, context)) {
            Ok((connector, _)) => connector.name,
            Err(refusal) => {
                self.tell_window_after(context, &by);
                return answer.give(Err(refusal));
            }
        };
        let rate = self.controller.document().settings().frame_rate();
        let start = rate.frame_start_at(self.state.player.playhead());
        // Панели рисуют после этого, поэтому подпись есть уже в этом кадре.
        self.state.voice = Some(VoiceView::preparing(start));
        self.state.notify(notices::recording_started_by(&name));
        self.last_sign = self.last_sign.next();
        self.asked_voice = Some(AskedVoice {
            record,
            by,
            name,
            answer,
            sign: self.last_sign,
            is_seen: false,
        });
        context.request_repaint();
    }

    /// Подпись, которую ещё не видели. Есть она в каждом кадре, пока о ней спрашивают.
    pub(crate) fn unseen_sign(&self) -> Option<SignNumber> {
        let unseen = self.asked_voice.as_ref().filter(|asked| !asked.is_seen);
        unseen.map(|asked| asked.sign)
    }

    /// Кадр с этой подписью побывал на экране.
    pub(crate) fn sign_is_seen(&mut self, sign: SignNumber) {
        if let Some(asked) = &mut self.asked_voice {
            asked.is_seen |= asked.sign == sign;
        }
    }

    /// Раз в кадр. Подпись увидели — запись начинается. Программе уже отказали — подпись убирают.
    pub(in crate::app) fn follow_asked_voice(&mut self, context: &Context) {
        let is_settled = |asked: &mut AskedVoice| asked.is_seen || asked.answer.is_given_up();
        let Some(asked) = self.asked_voice.take_if(is_settled) else {
            if self.asked_voice.is_some() {
                // Без следующего кадра не узнать, показали ли этот.
                context.request_repaint();
            }
            return;
        };
        self.state.voice = None;
        // Срок мог выйти в этот самый миг. Кто успел первым, решается здесь, до микрофона.
        if !asked.answer.begin() {
            return self.state.notify(notices::recording_unseen(&asked.name));
        }
        // Пока подпись шла на экран, могло измениться что угодно: проверяют всё заново.
        let done = self.fulfil(WindowWish::Record(asked.record), &asked.by, context);
        if done.is_err() {
            self.state.notify(notices::RECORDING_CANCELLED);
        }
        self.tell_window_after(context, &asked.by);
        asked.answer.give(done);
    }

    /// Запись отменили раньше, чем включили микрофон. `false` — её никто и не просил.
    pub(in crate::app) fn cancel_asked_voice(&mut self) -> bool {
        let Some(asked) = self.asked_voice.take() else {
            return false;
        };
        self.state.voice = None;
        self.voice_end = Some(VoiceRecordingEnd::Cancelled);
        self.state.notify(notices::RECORDING_CANCELLED);
        // Ответ тот же, что и при отмене на отсчёте: просьбу приняли, а чем кончилось, сказано в чтении. Там это обязано уже быть.
        self.tell_voice();
        asked.answer.give(Ok(()));
        true
    }

    /// Начинает запись от имени программы. Всё, чего человек не увидел бы или не смог бы остановить, — отказ.
    pub(super) fn record_wanted(&mut self, by: &Asker, context: &Context) -> Result<(), Refusal> {
        let (connector, allowed) = self.may_record(by, context)?;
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

    /// Можно ли ей начать запись. Ничего не меняет.
    fn may_record(&self, by: &Asker, context: &Context) -> Result<(Connector, Warrant), Refusal> {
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
        Ok((connector, allowed))
    }

    /// Заканчивает запись, которую начала эта же программа, как её закончила бы кнопка: во время отсчёта — отменяет, потом — ставит дубль. Чужую, человека или другой программы, не
    /// трогает.
    pub(super) fn stop_recording_wanted(&mut self, by: &Asker) -> Result<(), Refusal> {
        let own = self.door.connector_of(by.client).map(|own| own.id);
        let is_own = if let Some(asked) = &self.asked_voice {
            let asker = self.door.connector_of(asked.by.client);
            own.is_some() && asker.map(|asker| asker.id) == own
        } else if let Some(voice) = &self.voice {
            own.is_some_and(|own| voice.started_by().is_program(&own))
        } else {
            return Ok(());
        };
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
