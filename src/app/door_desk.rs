//! Дверь для чужих программ в живом окне: включает каналы по настройкам и меняет проект, когда об этом просят снаружи.
//!
//! Странице настроек достаётся готовое: снимок [`EditorApp::door_view`] и просьбы [`EditorApp::apply_connections`].
use super::{EditorApp, close::CloseState, file_dialogs::FilePurpose};
use crate::{
    session::{
        door::{DoorAction, DoorAnswer, DoorView},
        project::{Errand, Next, Unsaved},
    },
    state::connections::NewSecret,
    ui::connections::{self, ConnectionsAction},
};
use kernel::reasons;
use protocol::{ConnectorId, Refusal, RefusalCode};
use std::path::Path;

impl EditorApp {
    /// Раз в кадр: дверь следует за настройками, а просьбы снаружи — за человеком.
    pub(super) fn follow_door(&mut self) {
        let settings = self.workspace.settings();
        self.door.follow(&settings.door, &settings.clients);
        self.lend_card();
        while let Some(errand) = self.errands.take() {
            let Errand {
                next,
                unsaved,
                answer,
            } = errand;
            answer.give(self.change_project(next, unsaved));
        }
    }

    /// Пока дверь открыта, чужим программам считают на видеокарте окна, по его полкам и так, как просил человек.
    fn lend_card(&self) {
        if !self.door.is_open() {
            return;
        }
        if let Some(card) = &self.card {
            let settings = self.workspace.settings();
            let prepared = settings.render_cache.style(self.cache_desk.trials());
            self.lent_card.lend(card, self.playback.shelves(), prepared);
        }
    }

    /// Всё, что страница показывает о двери.
    pub(super) fn door_view(&self) -> DoorView {
        self.door.view()
    }

    pub(super) fn apply_connections(&mut self, action: ConnectionsAction) {
        match action {
            ConnectionsAction::Ask(action) => self.ask_door(action),
            ConnectionsAction::ChooseFolder(connector) => {
                self.ask_for_file(FilePurpose::DoorFolder(connector));
            }
        }
    }

    /// Просьба владельца. Секрет в ответе показывают один раз, а отказ остаётся на странице, пока не удастся следующая.
    fn ask_door(&mut self, action: DoorAction) {
        let answer = self.door.carry_out(action);
        let page = &mut self.state.settings.connections;
        page.problem = answer.as_ref().err().map(ToString::to_string);
        if let Ok(DoorAnswer::Secret { connector, secret }) = answer {
            page.open = Some(connector.clone());
            page.secret = Some(NewSecret { connector, secret });
        }
    }

    /// Добавляет папку к правам программы. Права, составленные по-своему, не трогает: ступенью их не выразить.
    pub(super) fn open_folder_to(&mut self, connector: &ConnectorId, folder: &Path) {
        let view = self.door.view();
        let known = view.connectors.into_iter();
        let mut known = known.filter(|known| known.connector.id == *connector);
        let Some(mut access) = known.next().and_then(|known| known.access) else {
            return;
        };
        let folder = folder.display().to_string();
        if !access.folders.contains(&folder) {
            access.folders.push(folder);
        }
        self.ask_door(DoorAction::SetGrants {
            connector: connector.clone(),
            grants: access.grants(),
        });
    }

    /// Просьба чужой программы видна, где бы человек ни был.
    pub(super) fn show_door_question(&mut self, ui: &mut egui::Ui) {
        let questions = self.door.questions();
        if questions.is_empty() {
            return;
        }
        // Счёт секунд на плашке идёт сам.
        let every = self.config.background.diagnostics_interval;
        ui.ctx().request_repaint_after(every);
        let allow_for = self.workspace.settings().door.allow_for();
        let answered = connections::show_question(ui, &self.config, &questions, allow_for);
        if let Some((question, answer)) = answered {
            let asked = self.door.carry_out(DoorAction::Answer { question, answer });
            // Пока человек читал, срок мог выйти: программа спросит снова.
            if asked.is_err() {
                self.state.notify("Too late: the program will ask again.");
            }
        }
    }

    /// Открывает другой проект по просьбе чужой программы, тем же путём, что и по просьбе человека.
    fn change_project(&mut self, next: Next, unsaved: Unsaved) -> Result<(), Refusal> {
        if self.is_person_busy() {
            return Err(Refusal::new(RefusalCode::Busy).because(reasons::WINDOW_BUSY));
        }
        let coming = self.save.coming(next, unsaved.may_lose());
        self.apply_save_event(coming)
    }

    /// Человек посреди дела, которое чужая просьба оборвала бы. Открытые настройки не в счёт: в них смотрят, что программа
    /// делает.
    fn is_person_busy(&self) -> bool {
        self.save.question().is_some()
            || self.save.asks_now()
            || self.save.dialog_open()
            || self.close != CloseState::Open
            || self.export_ui.is_open()
            || self.project_settings.is_open()
            || self.controller.gesture_active()
            || self.voice.is_some()
    }
}
