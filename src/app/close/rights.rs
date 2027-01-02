//! Закрытие и права чужих программ. Пока отнятое на карточке не записано, окно не уходит молча: после перезапуска отнятое
//! вернулось бы. Порядок тот же, что у сохранения проекта, — сказать и дать человеку решить.
use super::{CloseState, EditorApp};
use crate::{
    session::project::PLACE_ANSWERS_WITHIN,
    ui::confirm::{self, RightsCloseAnswer},
};
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub(in crate::app) struct DoorAtClosing {
    /// С какого мига закрытие ждёт, чем кончится запись списка.
    waits_since: Option<Instant>,
    /// Человек велел закрыть, хотя не записано.
    is_let_go: bool,
}

impl EditorApp {
    /// Не даёт двери закрыть окно прямо сейчас: список ещё пишут или он не записался. Зовут, когда с проектом уже расстались.
    pub(super) fn holds_for_the_door(&mut self) -> bool {
        if !self.save.is_close_approved() || self.door_close.is_let_go {
            return false;
        }
        self.take_door_answers();
        let is_asking = self.close == CloseState::AsksAboutRights;
        let is_writing = !self.door_asked.is_empty();
        if is_writing && !is_asking {
            let since = self.door_close.waits_since.get_or_insert_with(Instant::now);
            // Молчащий диск держит запись сколько угодно: ждут недолго, потом спрашивают человека.
            if since.elapsed() < PLACE_ANSWERS_WITHIN {
                return true;
            }
        }
        // Отнятое, но не записанное, пропадёт вместе с окном. Неудачу, которой человек ещё не видел, — тоже показать.
        let is_untold = self.door.is_unsaved() || self.state.settings.connections.is_problem_unseen;
        if !is_writing && !is_untold {
            if is_asking {
                // Записалось, пока спрашивали: спрашивать больше не о чем.
                self.close = CloseState::Open;
            }
            return false;
        }
        self.close = CloseState::AsksAboutRights;
        true
    }

    /// Через сколько посмотреть снова, если запись списка так и не отзовётся.
    pub(super) fn waits_for_the_door_for(&self) -> Option<Duration> {
        let since = self.door_close.waits_since?;
        let is_waiting = !self.door_asked.is_empty();
        is_waiting.then(|| PLACE_ANSWERS_WITHIN.saturating_sub(since.elapsed()))
    }

    pub(in crate::app) fn show_rights_close_question(&mut self, ui: &mut egui::Ui) {
        if self.close != CloseState::AsksAboutRights {
            return;
        }
        let Some(answer) = confirm::show_rights_close(ui, &self.config) else {
            return;
        };
        self.close = CloseState::Open;
        match answer {
            // Разрешение на закрытие забирают и не используют: следующая просьба начнёт сначала.
            RightsCloseAnswer::Stay => {
                let _revoked = self.save.take_close_approval();
            }
            RightsCloseAnswer::CloseAnyway => self.door_close.is_let_go = true,
        }
        // Разрешение на закрытие читается в начале следующего кадра.
        ui.ctx().request_repaint();
    }
}
