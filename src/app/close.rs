//! Подтверждённое закрытие: документ уже защищён SaveFlow, но окно нельзя разрушать,
//! пока потоки движка держат кадры видеокарты.
//!
//! Свёрнутому окну система кадров не даёт, а закрыть его могут и тогда. Поэтому закрытие ведёт не кадр: [`EditorApp::close_is_asked`] и [`EditorApp::follow_closing`] зовёт цикл
//! событий. Кадр нужен только для вопроса, и тогда окно показывают.
mod finishing;
mod rights;
#[cfg(test)]
pub(super) mod tests;
mod voice;

use super::EditorApp;
use crate::{
    session::project::PLACE_ANSWERS_WITHIN,
    ui::confirm::{self, ExportCloseAnswer},
    workspace::SettingsHome,
};
use finishing::Finishing;
pub(super) use rights::DoorAtClosing;
use std::time::Duration;
pub(super) use voice::VoiceAtClosing;

#[derive(Debug, PartialEq)]
pub(super) enum CloseState {
    Open,
    /// Идёт экспорт: пользователь решает, бросить его или остаться.
    AsksAboutExport,
    /// Отнятое у чужих программ не записалось: пользователь решает, закрыть всё равно или остаться.
    AsksAboutRights,
    /// Доделывают то, что закрытие оборвало бы.
    FinishesWorks(Finishing),
    /// Движок остановлен, окну отправлена команда закрыться.
    Complete,
}

/// Что стало с просьбой закрыть окно.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "без взгляда на итог окно не закроется"]
pub(crate) enum Closing {
    /// Никто не просил, или человек решил остаться.
    NotAsked,
    /// Пишут проект, доделывают начатое. Человек для этого не нужен.
    Underway,
    /// Без него не решить: в окне вопрос или слова о том, что сорвалось.
    PersonDecides,
    /// Всё сбережено и остановлено: окну пора исчезнуть.
    Done,
}

impl EditorApp {
    /// Закрыть окно попросила система: крестиком или из меню на панели задач. Кадра для этого не нужно.
    pub(crate) fn close_is_asked(&mut self) -> Closing {
        if self.close != CloseState::Complete {
            self.follow_others();
            self.request_close();
        }
        self.follow_closing()
    }

    /// Двигает начатое закрытие. Кадры, если они есть, делают то же самое.
    pub(crate) fn follow_closing(&mut self) -> Closing {
        if self.close == CloseState::Complete {
            return Closing::Done;
        }
        if !self.is_closing() {
            return Closing::NotAsked;
        }
        self.follow_others();
        if matches!(self.close, CloseState::FinishesWorks(_)) {
            // Итог работы и ответ полки ставит на место окно, и слова о неудаче — тоже его.
            self.follow_ended_works();
            self.follow_shelves();
        }
        self.pump_save();
        if self.close_if_allowed() {
            return Closing::Done;
        }
        let is_called_off = std::mem::take(&mut self.closing_is_called_off);
        if is_called_off || self.asks_before_closing() {
            Closing::PersonDecides
        } else if self.is_closing() {
            Closing::Underway
        } else {
            Closing::NotAsked
        }
    }

    /// Через сколько заглянуть в [`Self::follow_closing`], даже если никто не позовёт. Срок здесь один: сколько ещё молчать о затянувшемся деле. Обо всём остальном цикл
    /// событий будят: доделали работу, записали проект, за человека решила другая программа.
    pub(crate) fn looks_at_closing_in(&self, closing: Closing) -> Option<Duration> {
        match closing {
            Closing::Underway => self
                .stays_silent_for()
                .or_else(|| self.waits_for_the_door_for()),
            Closing::NotAsked | Closing::PersonDecides | Closing::Done => None,
        }
    }

    fn is_closing(&self) -> bool {
        self.close != CloseState::Open
            || self.closing_is_called_off
            || self.homeless.is_some()
            || self.save.is_closing()
    }

    fn asks_before_closing(&self) -> bool {
        matches!(
            self.close,
            CloseState::AsksAboutExport | CloseState::AsksAboutRights
        ) || self.asks_about_works()
            || self.homeless.is_some()
            || self.save.question().is_some()
            || self.save.asks_now()
    }

    /// Настройки, которые последний раз пишет тот, кто уже убрал окно: [`SettingsHome::write_last`].
    pub(crate) fn settings_home(&self) -> SettingsHome {
        self.workspace.home().clone()
    }

    /// Просьба закрыть окно от системы или из меню. Вопрос об экспорте идёт первым, но сам
    /// экспорт живёт до настоящего закрытия: от вопроса о правках ещё можно отказаться.
    pub(super) fn request_close(&mut self) {
        if self.close == CloseState::Open && !self.save.is_closing() {
            self.takes_voice_back();
            // Прежнее «закрыть всё равно» касалось прежней просьбы.
            self.door_close = DoorAtClosing::default();
        }
        self.goes_on_closing();
    }

    /// То же посреди уже начатого закрытия: сказанное человеком раньше остаётся в силе.
    fn goes_on_closing(&mut self) {
        self.keep_voice_take_soon();
        if matches!(self.close, CloseState::FinishesWorks(_)) {
            // Просьба повторилась: окно и так закроется, как только доделает начатое.
            return;
        }
        if self.close == CloseState::AsksAboutRights {
            // Вопрос уже на экране.
            return;
        }
        // Вопрос о правках уже на экране: второй поверх него только запутал бы.
        let asks_about_edits = self.save.question().is_some();
        if asks_about_edits && self.voice_at_closing() == VoiceAtClosing::Over {
            self.part_with_the_project();
        } else if self.has_exports() {
            self.close = CloseState::AsksAboutExport;
        } else {
            self.close_after_works();
        }
    }

    /// Всё, что могло изменить проект, кончилось: пора решать, что делать с несохранённым.
    fn part_with_the_project(&mut self) {
        self.save
            .request_close(&mut self.controller, &mut self.save_events);
    }

    /// Правки защищены, потоки остановлены: окно можно разрушать.
    pub(crate) fn close_is_confirmed(&self) -> bool {
        self.close == CloseState::Complete
    }

    pub(super) fn show_export_close_question(&mut self, ui: &mut egui::Ui) {
        if self.close != CloseState::AsksAboutExport {
            return;
        }
        // Экспорт успел закончиться сам. Окно остаётся: итог ещё не прочитан.
        if !self.has_exports() {
            self.close = CloseState::Open;
            return;
        }
        let Some(answer) = confirm::show_export_close(ui, &self.config) else {
            return;
        };
        self.close = CloseState::Open;
        if answer == ExportCloseAnswer::StopAndClose {
            self.close_after_works();
            // Разрешение на закрытие читается в начале следующего кадра.
            ui.ctx().request_repaint();
        }
    }

    /// Разрешение читается до нового ввода: иначе успешная запись могла бы разрешить
    /// закрытие, а тот же кадр интерфейса успел бы внести несохранённую правку.
    pub(super) fn follow_close_approval(&mut self, context: &egui::Context) -> bool {
        let is_closed = self.close_if_allowed();
        if is_closed {
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        is_closed
    }

    /// Разрешили закрыть — останавливает всё и отвечает `true`.
    fn close_if_allowed(&mut self) -> bool {
        self.follow_works_before_close();
        if self.holds_for_the_door() || !self.save.take_close_approval() {
            return false;
        }
        // После этого править больше некому. Правка, успевшая раньше, без спроса не пропадёт.
        self.errands.give_up();
        // Раньше двери: она ждёт, пока чужие программы закончат, а кадры, которые стоят в очереди, начались бы за это время.
        self.engine_ports.pause();
        self.last_work.stop_accepting();
        self.door.close();
        self.follow_others();
        // Последний взгляд перед тем, что уже не вернуть: программы не станет вместе со всем, что живёт только в памяти. Голос — первым: его дубль и сам правит проект.
        let voice = self.voice_at_closing();
        if voice != VoiceAtClosing::Over || self.save.has_new_work() {
            // Окно остаётся, и дверь следующий кадр откроет снова.
            self.engine_ports.resume();
            self.last_work.accept_again();
            self.goes_on_closing();
            return false;
        }
        let host = self.controller.host();
        let home = self.controller.home();
        let in_file = (!home.has_work(host)).then(|| host.work_version());
        home.is_closed(in_file, self.save.left());
        self.last_work.is_settled();
        self.shut_down();
        true
    }

    /// Закрытие решено: останавливает всё, что работает за окном. Открыть заново уже ничего нельзя.
    pub(super) fn shut_down(&mut self) {
        // Человек мог и отказаться сохранять: передумать за него автосохранение уже не должно.
        self.save.stop_saving_itself();
        self.cancel_every_export();
        // Кадр для чужой программы рисуют на видеокарте окна: дождаться его надо раньше, чем её закроют.
        self.engine_ports.close();
        self.last_work.stop_exports();
        self.lent_card.take_back();
        self.frames.clear();
        // Дожидается потоков проигрывателя: дорисовать остаётся не больше одного кадра.
        self.playback.shutdown();
        self.black_box.stop();
        // Другое окно с этим же проектом ждёт, когда сможет в него писать.
        self.controller.home().let_go();
        // Всё, чего ждать нельзя было, пока окно жило. Диск не ответил — недоделанное доделает следующий запуск: замок без хозяина никого не
        // держит, а о копии просто спросят ещё раз.
        self.controller.home().finish_chores(PLACE_ANSWERS_WITHIN);
        self.close = CloseState::Complete;
    }
}
