//! Дверь для чужих программ в живом окне: включает каналы по настройкам и меняет проект, когда об этом просят снаружи.
//!
//! Странице настроек достаётся готовое: снимок [`EditorApp::door_view`] и просьбы [`EditorApp::apply_connections`].
use super::{EditorApp, close::CloseState, file_dialogs::FilePurpose, variant_reading::names_of};
use crate::{
    session::{
        door::{DoorAction, DoorAnswer, DoorView},
        project::{Errand, Next, Unsaved},
    },
    state::connections::{ConnectorPast, NewSecret, StandingEdit},
    ui::{
        connections::{self, ConnectionsAction},
        notices,
        variants::{MAIN, changes, name_of},
    },
};
use kernel::reasons;
use protocol::{
    ClientId, ConnectorId, EditMode, PastEdit, Reach, Refusal, RefusalCode, RevertWork, Revision,
};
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
            ConnectionsAction::Revert {
                connector,
                edit,
                reach,
            } => self.revert_connector(&connector, edit, reach),
        }
    }

    /// Правки программы, чей список раскрыт, которые ещё стоят в показанной ветке.
    pub(super) fn connector_past(&self, door: &DoorView) -> Option<ConnectorPast> {
        let undoing = self.state.settings.connections.undoing.as_ref()?;
        let edits = self.standing_edits(door, &undoing.connector).into_iter();
        let variants = self.controller.variants();
        let shown = variants.iter().find(|own| own.is_chosen);
        let name_of_variant = |id| {
            let from = variants.iter().find(|own| own.id == id);
            from.map_or(MAIN, name_of)
        };
        let edits = edits.map(|edit| StandingEdit {
            revision: edit.revision,
            words: match (edit.from_variant, edit.label) {
                (Some(from), _) => format!("Took work from “{}”", name_of_variant(from)),
                (None, Some(label)) => connections::edit_words(&label),
                (None, None) => "A change".to_owned(),
            },
        });
        Some(ConnectorPast {
            connector: undoing.connector.clone(),
            variant: shown.map_or(MAIN, name_of).to_owned(),
            edits: edits.collect(),
        })
    }

    /// От новых к старым. Программа могла уходить и возвращаться: номер у неё каждый раз свой.
    fn standing_edits(&self, door: &DoorView, connector: &ConnectorId) -> Vec<PastEdit> {
        let known = door.connectors.iter();
        let mut known = known.filter(|known| known.connector.id == *connector);
        let people = known.next().map(|known| known.people.clone());
        let people = people.unwrap_or_default();
        let past = match self.controller.past() {
            Ok(past) => past,
            Err(refusal) => {
                eprintln!("История ветки не прочиталась: {:?}", refusal.reason);
                Vec::new()
            }
        };
        let is_its = |edit: &PastEdit| edit.client.is_some_and(|by| people.contains(&by));
        let past = past.into_iter();
        past.filter(|edit| edit.is_standing && is_its(edit))
            .collect()
    }

    /// Отменяет работу программы. Не вышло — причина остаётся в её карточке, пока не удастся следующая отмена.
    fn revert_connector(&mut self, connector: &ConnectorId, edit: Revision, reach: Reach) {
        let door = self.door_view();
        let variant = self.controller.variant();
        let edits = self.standing_edits(&door, connector);
        let mut works = vec![(edit, reach)];
        if reach == Reach::FromHereOn {
            // Ядро снимает следующие правки того же подключения. Приходила программа не раз — у каждого своё начало.
            let later = edits.iter().filter(|own| own.revision >= edit);
            let mut starts: Vec<(Option<ClientId>, Revision)> = Vec::new();
            for own in later {
                match starts.iter_mut().find(|(by, _)| *by == own.client) {
                    Some((_, start)) => *start = own.revision.min(*start),
                    None => starts.push((own.client, own.revision)),
                }
            }
            works = starts
                .into_iter()
                .map(|(_, start)| (start, reach))
                .collect();
        }
        let mut undone = 0;
        let mut problem = None;
        for (edit, reach) in works {
            let work = RevertWork {
                variant,
                edit,
                reach,
                mode: EditMode::Apply,
            };
            match self.controller.revert_work(work) {
                Ok(done) => undone += done.undone.len().max(1),
                Err(refusal) => {
                    problem = Some(self.unreverted(&refusal));
                    break;
                }
            }
        }
        if undone > 0 {
            self.resync_selection();
            self.resync_marker();
            self.sync_playback_plan();
            let mut known = door.connectors.iter();
            let known = known.find(|known| known.connector.id == *connector);
            let name = known.map_or("the program", |known| known.connector.name.as_str());
            self.state
                .notify(format!("Undid {} of “{name}”.", changes(undone)));
        }
        if let Some(undoing) = &mut self.state.settings.connections.undoing {
            undoing.problem = problem;
        }
    }

    fn unreverted(&self, refusal: &Refusal) -> String {
        notices::unreverted_text(refusal, |units| {
            let document = self.controller.stored_document();
            names_of(units, [document, document])
        })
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
            || self.save.dialog_open()
            || self.close != CloseState::Open
            || self.export_ui.is_open()
            || self.project_settings.is_open()
            || self.controller.gesture_active()
            || self.voice.is_some()
    }
}
