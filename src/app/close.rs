//! Подтверждённое закрытие: документ уже защищён SaveFlow, но окно нельзя разрушать,
//! пока потоки движка держат кадры видеокарты.
use super::EditorApp;
use crate::{
    session::project::PLACE_ANSWERS_WITHIN,
    ui::confirm::{self, ExportCloseAnswer},
    workspace::SettingsHome,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CloseState {
    Open,
    /// Идёт экспорт: пользователь решает, бросить его или остаться.
    AsksAboutExport,
    /// Движок остановлен, окну отправлена команда закрыться.
    Complete,
}

impl EditorApp {
    /// Настройки, которые последний раз пишет тот, кто уже убрал окно: [`SettingsHome::write_last`].
    pub(crate) fn settings_home(&self) -> SettingsHome {
        self.workspace.home().clone()
    }

    /// Просьба закрыть окно от системы или из меню. Вопрос об экспорте идёт первым, но сам
    /// экспорт живёт до настоящего закрытия: от вопроса о правках ещё можно отказаться.
    pub(super) fn request_close(&mut self) {
        self.keep_voice_take_now();
        // Вопрос о правках уже на экране: второй поверх него только запутал бы.
        if self.has_exports() && self.save.question().is_none() {
            self.close = CloseState::AsksAboutExport;
            return;
        }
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
            self.save
                .request_close(&mut self.controller, &mut self.save_events);
            // Разрешение на закрытие читается в начале следующего кадра.
            ui.ctx().request_repaint();
        }
    }

    /// Разрешение читается до нового ввода: иначе успешная запись могла бы разрешить
    /// закрытие, а тот же кадр интерфейса успел бы внести несохранённую правку.
    pub(super) fn follow_close_approval(&mut self, context: &egui::Context) -> bool {
        if !self.save.take_close_approval() {
            return false;
        }
        // После этого править больше некому. Правка, успевшая раньше, без спроса не пропадёт.
        self.errands.give_up();
        // Раньше двери: она ждёт, пока чужие программы закончат, а кадры, которые стоят в очереди, начались бы за это время.
        self.engine_ports.pause();
        self.last_work.stop_accepting();
        self.door.close();
        self.follow_others();
        if self.save.has_new_work() {
            // Окно остаётся, и дверь следующий кадр откроет снова.
            self.engine_ports.resume();
            self.last_work.accept_again();
            self.request_close();
            return false;
        }
        self.controller.home().part_with_copies();
        self.last_work.is_settled();
        self.shut_down();
        context.send_viewport_cmd(egui::ViewportCommand::Close);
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
        self.cache_desk.stop();
        self.black_box.stop();
        // Другое окно с этим же проектом ждёт, когда сможет в него писать.
        self.controller.home().let_go();
        // Всё, чего ждать нельзя было, пока окно жило. Диск не ответил — недоделанное доделает следующий запуск: замок без хозяина никого не
        // держит, а о копии просто спросят ещё раз.
        self.controller.home().finish_chores(PLACE_ANSWERS_WITHIN);
        self.close = CloseState::Complete;
    }
}
