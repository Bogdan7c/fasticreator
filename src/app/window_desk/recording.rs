//! Запись голоса глазами чужих программ: просят её тем же окном, что и показ, и кончается просьба той же кнопкой, что под рукой.
//!
//! Микрофон личный. Поэтому программа ничего не пишет за спиной: идёт запись в открытом окне, с отсчётом и подписью, кто её начал, и человек обрывает её в любой миг. Свёрнутое
//! или закрытое другими окно отказывает. Угадывать этого не надо, доказывает кадр: сперва рисуют подпись, кто просит, и микрофон включают, только когда она побывала на экране
//! (`app::seen_sign`). Есть ли подпись в кадре, говорит тот, кто рисует плашку записи ([`DrawnWords`](crate::state::voice::DrawnWords)), а не сама просьба: общую строку сообщений занимает кто угодно. Не побывала за срок
//! из настроек — просьбе отказано, а микрофон так и не включали. Последнее слово — у потока микрофона, перед самым устройством: до него ещё ждут диска, и за это время могло измениться всё
//! (`StartedBy::cutoff`). Остановить свою запись программа вправе без кадра ([`HeldVoice`]). Запись рукой этого не ждёт: человек и так смотрит в окно. Свернули посреди записи — она идёт, а знак о ней остаётся в заголовке окна. Начатое человеком программа не трогает.
use super::super::{EditorApp, FrameReports, SignNumber, Signs, voice_recording::StartedBy};
use crate::{
    engine::to_project_time,
    session::{
        door::Connector,
        project::{Asker, Reply},
        window::{HeldVoice, busy_with, moment},
    },
    state::voice::{MicrophoneSound, PEAKS_PER_SECOND, VoiceStage, VoiceView},
    ui::notices,
};
use egui::Context;
use kernel::{Warrant, reasons};
use media_engine::recording::{LostSound, MicrophoneSign};
use protocol::{
    Refusal, RefusalCode,
    window::{VoiceRecordingEnd, VoiceRecordingStage, VoiceRecordingState, WindowBusy},
};
use std::{sync::Arc, time::Instant};

/// По такой доле секунды судят о громкости: короче — столбик пустеет между слогами. Не настройка: это измерение, а не вкус.
const LEVEL_OVER: usize = PEAKS_PER_SECOND as usize / 10;

/// Просьба о записи, пока подпись о ней не видели.
pub(in crate::app) struct AskedVoice {
    by: Asker,
    /// Имя коннектора.
    name: String,
    answer: Reply,
    sign: SignNumber,
    /// Когда узнали, что подпись побывала на экране.
    seen_at: Option<Instant>,
    /// Остановить запись вправе она с этого мига, а не с включения микрофона.
    held: Arc<HeldVoice>,
}

impl EditorApp {
    /// Подписывает на экране, кто сейчас включит микрофон. Включат его, когда подпись увидят: [`follow_asked_voice`](Self::follow_asked_voice).
    pub(in crate::app) fn announce_recording(
        &mut self,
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
                self.tell_person_of_unconfirmed(&by, &refusal);
                self.tell_window_after(context, &by);
                return answer.give(Err(refusal));
            }
        };
        let rate = self.controller.document().settings().frame_rate();
        let start = rate.frame_start_at(self.state.player.playhead());
        // Панели рисуют после этого, поэтому подпись есть уже в этом кадре.
        self.state.voice = Some(VoiceView::preparing(start, Some(name.as_str().into())));
        self.state.notify(notices::recording_started_by(&name));
        self.last_sign = self.last_sign.next();
        let held = self.held_by(&by);
        self.window_teller.desk().holds_voice(&held);
        self.asked_voice = Some(AskedVoice {
            by,
            name,
            answer,
            sign: self.last_sign,
            seen_at: None,
            held,
        });
        context.request_repaint();
    }

    /// Запись этой программы: с какого бы соединения она ни пришла, остановить её она вправе.
    fn held_by(&self, by: &Asker) -> Arc<HeldVoice> {
        let host = self.controller.host().clone();
        let own = host.connector_of(by.client);
        HeldVoice::by(by.operation.clone(), move |client| {
            own.is_some() && host.connector_of(client) == own
        })
    }

    /// Сразу после панелей: имя на плашку не поместилось. Ждать нечего, следующий кадр будет таким же, и программе называют причину, а не молчат до срока.
    pub(in crate::app) fn refuse_unreadable_program(&mut self) {
        let is_cut = self.state.drawn_program.is_some_and(|own| !own.is_whole);
        let Some(asked) = self.asked_voice.take_if(|_| is_cut) else {
            return;
        };
        self.state.voice = None;
        self.state
            .notify(notices::recording_name_hidden(&asked.name));
        let hidden = Refusal::new(RefusalCode::Unavailable).because(reasons::VOICE_NAME_HIDDEN);
        asked.answer.give(Err(hidden));
    }

    /// Человеку тоже надо знать, почему программа микрофона не получит: иначе он винил бы её.
    fn tell_person_of_unconfirmed(&mut self, by: &Asker, refusal: &Refusal) {
        if refusal.reason.as_deref() == Some(reasons::WINDOW_UNCONFIRMED)
            && let Some(connector) = self.door.connector_of(by.client)
        {
            self.state
                .notify(notices::recording_unconfirmed(&connector.name));
        }
    }

    /// Всё, чего в собранном кадре ещё не видели.
    pub(crate) fn unseen_signs(&self, context: &Context) -> Signs {
        Signs {
            program: self.unseen_sign(context),
            trouble: self.unseen_trouble_sign(context),
        }
    }

    /// Кадр с этим побывал на экране.
    pub(crate) fn are_seen(&mut self, seen: Signs) {
        if let Some(sign) = seen.program {
            self.sign_is_seen(sign);
        }
        if let Some(sign) = seen.trouble {
            self.trouble_is_seen(sign);
        }
    }

    /// Можно ли на этой видеокарте узнать, что стало с кадром.
    pub(crate) fn frame_reports(&self) -> FrameReports {
        match self.screen_confirms_frames() {
            true => FrameReports::Given,
            false => FrameReports::Missing,
        }
    }

    /// Подпись, которую ещё не видели, если в собранном кадре она есть: имя программы нарисовано целиком, и ничего на нём не лежит.
    fn unseen_sign(&self, context: &Context) -> Option<SignNumber> {
        let asked = self.asked_voice.as_ref()?;
        // Система говорит, что окна не видно. Очередь показа примет такой кадр, как любой другой, а человеку он ничего не покажет.
        if asked.seen_at.is_some() || self.is_out_of_sight(context) {
            return None;
        }
        let drawn = self.state.drawn_program.filter(|own| own.is_whole)?;
        let is_uncovered = drawn.is_uncovered(context);
        // Кадры есть, а имя закрыто: назовут это, а не «окна не видно».
        let covered = (!is_uncovered).then(|| busy_with(WindowBusy::Question));
        asked.answer.is_held_up_by(covered);
        is_uncovered.then_some(asked.sign)
    }

    /// Кадр с этой подписью побывал на экране.
    fn sign_is_seen(&mut self, sign: SignNumber) {
        if let Some(asked) = self.asked_voice.as_mut().filter(|own| own.sign == sign) {
            asked.seen_at.get_or_insert_with(Instant::now);
        }
    }

    /// Раз в кадр, после остальных просьб. Подпись увидели — запись начинается. Программе уже отказали — подпись убирают, а передумала она сама — записи не будет.
    pub(in crate::app) fn follow_asked_voice(&mut self, context: &Context) {
        if self
            .asked_voice
            .as_ref()
            .is_some_and(|asked| asked.held.is_stopped())
        {
            self.cancel_asked_voice();
            return;
        }
        let is_settled =
            |asked: &mut AskedVoice| asked.seen_at.is_some() || asked.answer.is_given_up();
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
        let done = self.record_wanted(&asked, context);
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
    fn record_wanted(&mut self, asked: &AskedVoice, context: &Context) -> Result<(), Refusal> {
        self.follow_others();
        self.controller.check_project(asked.by.project)?;
        let (connector, allowed) = self.may_record(&asked.by, context)?;
        // Показ верен недолго: за это время человек ещё не мог забыть о нём и уйти от окна. Дольше ждали диска — включать микрофон уже нельзя, и решает это не окно.
        let unseen = || Refusal::new(RefusalCode::Unavailable).because(reasons::WINDOW_HIDDEN);
        let seen_at = asked.seen_at.ok_or_else(unseen)?;
        let fresh_for = self.workspace.settings().voice.seen_within();
        self.start_voice_recording(StartedBy::Program {
            name: connector.name.as_str().into(),
            allowed,
            watched: self.door.watch_closely(),
            held: Arc::clone(&asked.held),
            opens_by: seen_at.checked_add(fresh_for).unwrap_or(seen_at),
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
        if !self.screen_confirms_frames() {
            let unconfirmed = Refusal::new(RefusalCode::Unavailable);
            return Err(unconfirmed.because(reasons::WINDOW_UNCONFIRMED));
        }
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

    /// Можно ли на этой видеокарте узнать, что стало с кадром. Нельзя — показанным не доказать ни один.
    fn screen_confirms_frames(&self) -> bool {
        #[cfg(test)]
        return self.stand_screen.confirms;
        #[cfg(not(test))]
        self.card
            .as_ref()
            .is_some_and(|(gpu, _)| gpu.reports_presents())
    }

    /// До своей записи программа обычно дотягивается сама, без окна ([`HeldVoice`]). Сюда остановка приходит, когда просьба записать и сама ещё стояла в очереди. Чужую запись, человека или
    /// другой программы, не трогает.
    pub(super) fn stop_recording_wanted(&self, by: &Asker) -> Result<(), Refusal> {
        if self.window_teller.desk().raises_stop(by.client) {
            return Ok(());
        }
        match self.state.voice {
            None => Ok(()),
            Some(_) => Err(busy_with(WindowBusy::VoiceRecording)),
        }
    }

    /// Кладёт на стол окна, как идёт запись. Новостью это не становится: громкость меняется каждый кадр.
    pub(super) fn tell_voice(&self) {
        let now = self.state.voice.as_ref();
        self.window_teller.desk.tell_voice(VoiceRecordingState {
            is_microphone_open: self.state.microphone.is_lit(),
            microphone_does_not_answer: self.state.microphone == MicrophoneSign::DoesNotAnswer,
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
