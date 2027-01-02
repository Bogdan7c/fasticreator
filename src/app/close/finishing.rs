//! Заказанное человеком, что закрытие окна оборвало бы без следа: подгонка цвета, ввоз файлов, субтитры в файл, своя кривая на полке. Его доводят до конца и только потом закрывают.
//! Так же ждут голоса, который ещё не лёг на диск: замолчи диск хоть на минуту, сказанное живёт только в памяти.
//!
//! Остальное не держит окна: расшифровка речи, скачивание, кадры впрок кладут готовое на диск по частям и в другой раз продолжают с того же места.
use super::{CloseState, VoiceAtClosing};
use crate::widgets::deadline::wake_after;
use crate::{
    app::{EditorApp, voice_recording::VoiceRecording, window_controller::CutShort},
    session::works::Ticket,
    ui::{
        confirm::{self, WorksCloseAnswer},
        notices,
    },
};
use protocol::JobState;
use std::time::{Duration, Instant};

/// Чего ждут перед закрытием.
#[derive(Debug, PartialEq)]
pub(in crate::app) struct Finishing {
    since: Instant,
    /// Всё, чего ждали: сорвалось — человек узнаёт об этом, пока окно ещё здесь.
    works: Vec<Ticket>,
}

impl Finishing {
    fn begin(works: &[CutShort]) -> Self {
        let mut own = Self {
            since: Instant::now(),
            works: Vec::new(),
        };
        own.remember(works);
        own
    }

    fn remember(&mut self, works: &[CutShort]) {
        for CutShort { ticket, .. } in works {
            if !self.works.contains(ticket) {
                self.works.push(ticket.clone());
            }
        }
    }

    /// Сколько ещё молчать: кончится раньше — и говорить было не о чем. `None` — пора спросить.
    fn stays_silent_for(&self, appears_after: Duration) -> Option<Duration> {
        let left = appears_after.checked_sub(self.since.elapsed())?;
        (!left.is_zero()).then_some(left)
    }
}

impl EditorApp {
    /// Закрывает окно, когда кончится то, что оборвать нельзя. Нет такого — сразу.
    pub(super) fn close_after_works(&mut self) {
        let voice = self.voice_at_closing();
        let works = self.works_cut_short();
        if voice == VoiceAtClosing::Untold {
            self.stays_to_tell();
        } else if works.is_empty() && self.is_all_on_the_disk(voice) {
            self.part_with_the_project();
        } else {
            self.close = CloseState::FinishesWorks(Finishing::begin(&works));
        }
    }

    /// Нет ли того, что живёт только в этом окне: вещей, которые ещё летят на полку, или голоса.
    fn is_all_on_the_disk(&self, voice: VoiceAtClosing) -> bool {
        !self.shelves.is_waiting() && voice == VoiceAtClosing::Over
    }

    /// Окно остаётся: сперва человек прочтёт, что случилось.
    fn stays_to_tell(&mut self) {
        self.close = CloseState::Open;
        self.closing_is_called_off = true;
        self.show_voice_trouble();
    }

    fn works_cut_short(&self) -> Vec<CutShort> {
        self.controller
            .works_cut_short_by_closing(self.engine_ports.works())
    }

    /// Спрашивают ли о них уже. До этого окно молча ждёт.
    pub(super) fn asks_about_works(&self) -> bool {
        matches!(self.close, CloseState::FinishesWorks(_)) && self.stays_silent_for().is_none()
    }

    /// Сколько ещё молчать о том, чего ждут. `None` — говорить пора или не о чем.
    pub(super) fn stays_silent_for(&self) -> Option<Duration> {
        let CloseState::FinishesWorks(own) = &self.close else {
            return None;
        };
        own.stays_silent_for(self.config.layout.works.appears_after)
    }

    /// Кончилось ли всё, чего ждали. Тогда с проектом расстаются как обычно: о правке, которую внесла работа, спросят или запишут её сами.
    pub(super) fn follow_works_before_close(&mut self) {
        if !matches!(self.close, CloseState::FinishesWorks(_)) {
            return;
        }
        let voice = self.voice_at_closing();
        // Раньше взгляда на начатые: сорвётся любая между этими двумя взглядами — её увидят.
        let left = self.works_cut_short();
        let CloseState::FinishesWorks(finishing) = &mut self.close else {
            return;
        };
        // Одна работа вправе заказать следующую.
        finishing.remember(&left);
        let mut states = finishing
            .works
            .iter()
            .map(|own| self.controller.work_state(own));
        if states.any(|state| matches!(state, JobState::Failed { .. } | JobState::Outdated)) {
            self.call_off_closing();
        } else if voice == VoiceAtClosing::Untold {
            self.stays_to_tell();
        } else if left.is_empty() && self.is_all_on_the_disk(voice) {
            self.close = CloseState::Open;
            self.part_with_the_project();
        }
    }

    /// То, что доделывали перед закрытием, сорвалось. Окно остаётся: слова об этом прочтут в нём, и человек решит, закрывать ли.
    pub(in crate::app) fn call_off_closing(&mut self) {
        if matches!(self.close, CloseState::FinishesWorks(_)) {
            self.close = CloseState::Open;
            self.closing_is_called_off = true;
        }
    }

    pub(in crate::app) fn show_works_close_question(&mut self, ui: &mut egui::Ui) {
        if !matches!(self.close, CloseState::FinishesWorks(_)) {
            return;
        }
        if let Some(left) = self.stays_silent_for() {
            confirm::hold_input(ui);
            wake_after(ui.ctx(), left);
            return;
        }
        let mut doing: Vec<&str> = self.works_cut_short().iter().map(|own| own.doing).collect();
        if self.shelves.is_waiting() {
            doing.push(notices::WRITING_TO_SHELVES);
        }
        let voice = self.voices().any(VoiceRecording::holds_closing).then(|| {
            let left = self.unsaved_voice().unwrap_or_default();
            notices::voice_only_in_memory(left.as_secs_f64())
        });
        doing.extend(voice.as_deref());
        // Поиск и путь по нему — две работы с одним именем.
        doing.dedup();
        let question = notices::works_close_question(&doing);
        let Some(answer) = confirm::show_works_close(ui, &self.config, &question) else {
            return;
        };
        let CloseState::FinishesWorks(finishing) =
            std::mem::replace(&mut self.close, CloseState::Open)
        else {
            return;
        };
        if answer == WorksCloseAnswer::StopAndClose {
            for work in &finishing.works {
                self.controller.stop_work(work);
            }
            self.gives_voice_up();
            self.part_with_the_project();
            // Разрешение на закрытие читается в начале следующего кадра.
            ui.ctx().request_repaint();
        }
    }
}
