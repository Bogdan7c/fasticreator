//! Дверь для чужих программ в живом окне: включает каналы по настройкам и меняет проект, когда об этом просят снаружи.
//!
//! Панели настроек достаётся готовое: снимок [`EditorApp::door_view`] и просьбы [`EditorApp::ask_door`]; каналы, адрес и пределы
//! она меняет обычной правкой настроек, [`WorkspaceAction::SetDoor`](crate::workspace::WorkspaceAction::SetDoor).
use super::{EditorApp, close::CloseState};
use crate::session::{
    door::{DoorAction, DoorAnswer, DoorError, DoorView},
    project::{Errand, Next, Unsaved, has_nothing_to_lose},
};
use kernel::reasons;
use protocol::{Refusal, RefusalCode};

impl EditorApp {
    /// Раз в кадр: дверь следует за настройками, а просьбы снаружи — за человеком.
    pub(super) fn follow_door(&mut self) {
        let settings = self.workspace.settings();
        self.door.follow(&settings.door, &settings.clients);
        while let Some(errand) = self.errands.take() {
            let Errand {
                next,
                unsaved,
                answer,
            } = errand;
            answer.give(self.change_project(next, unsaved));
        }
    }

    /// Всё, что панель показывает о двери.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "ждёт панели настроек: её нарисуют следующим шагом"
        )
    )]
    pub fn door_view(&self) -> DoorView {
        self.door.view()
    }

    /// Просьба владельца из панели. Секрет в ответе показывают один раз.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "ждёт панели настроек: её нарисуют следующим шагом"
        )
    )]
    pub fn ask_door(&mut self, action: DoorAction) -> Result<DoorAnswer, DoorError> {
        self.door.carry_out(action)
    }

    /// Открывает другой проект по просьбе чужой программы, тем же путём, что и по просьбе человека.
    fn change_project(&mut self, next: Next, unsaved: Unsaved) -> Result<(), Refusal> {
        if self.is_person_busy() {
            return Err(Refusal::new(RefusalCode::Busy).because(reasons::WINDOW_BUSY));
        }
        let host = self.controller.host().clone();
        if unsaved == Unsaved::Refuse && !has_nothing_to_lose(host.file_state()) {
            return Err(Refusal::new(RefusalCode::NotAllowedHere).because(reasons::PROJECT_UNSAVED));
        }
        let before = host.revision();
        self.save.accept(next, &mut self.save_events);
        self.flush_save_events();
        // Почему ядро не открыло проект, окно уже сказало человеку.
        if host.revision() == before {
            return Err(Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_READ));
        }
        Ok(())
    }

    /// Человек посреди дела, которое чужая просьба оборвала бы. Открытые настройки не в счёт: в них смотрят, что программа
    /// делает.
    fn is_person_busy(&self) -> bool {
        self.save.question().is_some()
            || self.save.dialog_open()
            || self.close != CloseState::Open
            || self.export_ui.is_open()
            || self.project_settings.is_open()
            || self.controller.gesture_active()
            || self.voice.is_some()
    }
}
