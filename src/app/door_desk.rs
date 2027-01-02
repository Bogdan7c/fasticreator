//! Дверь для чужих программ в живом окне: включает каналы по настройкам и меняет проект, когда об этом просят снаружи.
//!
//! Странице настроек достаётся готовое: снимок [`EditorApp::door_view`] и просьбы [`EditorApp::apply_connections`].
use super::{
    EditorApp, file_dialogs::FilePurpose, variant_reading::names_of,
    window_controller::ShownVersion, window_desk::has_person_acted,
};
use crate::widgets::deadline::wake_after;
use crate::{
    engine::ports::WindowCard,
    model::project::Project,
    session::{
        door::{Asked, DoorAction, DoorAnswer, DoorError, DoorView},
        project::{Errand, Leaving, Next, Wish, coming},
        window::{WindowWish, busy_with},
    },
    state::connections::{ConnectorPast, NewSecret, StandingEdit},
    ui::{
        connections::{self, ConnectionsAction},
        notices,
        variants::{MAIN, changes, name_of},
    },
};
use egui::Context;
use protocol::{
    ClientId, ConnectorId, EditMode, NamedObject, ObjectId, PastEdit, Place, Reach, Refusal,
    RevertWork, Revision, Unit, VariantId,
};
use std::{
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

/// История ветки, прочитанная для одной её версии: правка и чего она коснулась.
#[derive(Debug)]
pub(super) struct KnownPast {
    version: ShownVersion,
    edits: Vec<(PastEdit, String)>,
}

/// Имя вещи, какой её оставила правка: в документе её может уже и не быть. Безымянную называют по виду и месту.
fn name_of_touched(touched: &NamedObject, document: &Project) -> String {
    match (&touched.object, &touched.title) {
        (ObjectId::Track(_), Some(name)) => format!("Track {name}"),
        (_, Some(name)) => name.clone(),
        (object, None) => {
            let whole = Unit {
                object: object.clone(),
                place: Place::root(VariantId::MAIN),
                part: None,
            };
            let names = names_of(&[whole], [document, document]);
            names.into_iter().next().unwrap_or_default()
        }
    }
}

impl EditorApp {
    /// Всё ли, о чём просили дверь, сделано и забрано окном.
    #[cfg(test)]
    pub(super) fn is_door_at_rest(&self) -> bool {
        self.door_asked.is_empty() && self.door.is_at_rest()
    }

    /// Раз в кадр: дверь следует за настройками, а просьбы снаружи — за человеком.
    pub(super) fn follow_door(&mut self, context: &Context) {
        self.take_door_answers();
        self.follow_presence(context);
        // Снимок лежит на столе раньше, чем дверь впустит первого.
        self.tell_window(context);
        let settings = self.workspace.settings();
        self.door.follow(&settings.door, &settings.clients);
        self.lend_card();
        self.follow_pointing();
        self.bring_control(context);
        if has_person_acted(context) {
            // Просьбы подождут кадр: сначала то, что человек нажал, глядя на прежний.
            context.request_repaint();
            return;
        }
        while let Some(Errand { wish, answer }) = self.errands.take() {
            let done = match wish {
                Wish::Project { next, leaving } => {
                    let done = self.change_project(next, leaving, context);
                    self.tell_window(context);
                    done
                }
                Wish::Find(finding) => {
                    self.look_for_control(*finding, answer, context);
                    continue;
                }
                Wish::Window { wish, by } => {
                    if let WindowWish::Record(_) = *wish {
                        // Ответят ей позже: когда человек увидит, что микрофон сейчас включат.
                        self.announce_recording(by, answer, context);
                        continue;
                    }
                    let done = self.fulfil(*wish, &by, context);
                    self.tell_window_after(context, &by);
                    done
                }
            };
            // Получив ответ, программа сразу прочитает снимок: сделанное обязано в нём уже быть.
            answer.give(done);
        }
        // Включают микрофон последним: остальное, о чём успели попросить, могло это отменить.
        self.follow_asked_voice(context);
    }

    /// Службам и чужим программам считают на видеокарте окна, по его полкам. Как считать, порт спросит у настроек сам, в миг просьбы.
    fn lend_card(&self) {
        let card = self.card.as_ref().map(|(gpu, neural)| WindowCard {
            gpu,
            neural,
            solids: self.playback.solids(),
        });
        let shelves = self.playback.shelves();
        if self.lent_card.lend(card, shelves, &self.format_trials) {
            // Ряд начал работать раньше первого кадра окна, и кому-то карты могло не хватить. Прежний отказ к делу больше не относится.
            self.engine_ports.objects().card_is_here();
            self.engine_ports.afresh().all();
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
    pub(super) fn connector_past(&mut self, door: &DoorView) -> Option<ConnectorPast> {
        let connector = self.state.settings.connections.undoing.as_ref()?;
        let connector = connector.connector.clone();
        let edits = self.standing_edits(door, &connector).into_iter();
        let variants = self.controller.variants();
        let shown = variants.iter().find(|own| own.is_chosen);
        let name_of_variant = |id| {
            let from = variants.iter().find(|own| own.id == id);
            from.map_or(MAIN, name_of)
        };
        let edits = edits.map(|(edit, touched)| StandingEdit {
            revision: edit.revision,
            made_at: edit
                .made_at
                .and_then(|at| UNIX_EPOCH.checked_add(Duration::from_secs(at))),
            touched,
            words: match (edit.from_variant, edit.label) {
                (Some(from), _) => format!("Took work from “{}”", name_of_variant(from)),
                (None, Some(label)) => connections::edit_words(&label),
                (None, None) => "A change".to_owned(),
            },
        });
        Some(ConnectorPast {
            connector,
            variant: shown.map_or(MAIN, name_of).to_owned(),
            edits: edits.collect(),
        })
    }

    /// От новых к старым, и чего каждая коснулась. Программа могла уходить и возвращаться: номер у неё каждый раз свой.
    fn standing_edits(
        &mut self,
        door: &DoorView,
        connector: &ConnectorId,
    ) -> Vec<(PastEdit, String)> {
        let known = door.connectors.iter();
        let mut known = known.filter(|known| known.connector.id == *connector);
        let people = known.next().map(|known| known.people.clone());
        let people = people.unwrap_or_default();
        let is_its = |edit: &PastEdit| edit.client.is_some_and(|by| people.contains(&by));
        let past = self.known_past().iter();
        past.filter(|(edit, _)| edit.is_standing && is_its(edit))
            .cloned()
            .collect()
    }

    /// История показанной ветки. Читают её один раз на версию: пока список раскрыт, окно рисуется и тогда, когда в проекте
    /// ничего не меняется.
    fn known_past(&mut self) -> &[(PastEdit, String)] {
        let version = self.controller.shown_version();
        let known = self.known_past.take();
        let known = known.filter(|known| known.version == version);
        let known = known.unwrap_or_else(|| {
            let past = self.controller.past().unwrap_or_else(|refusal| {
                eprintln!("История ветки не прочиталась: {:?}", refusal.reason);
                Vec::new()
            });
            let document = self.controller.confirmed_document();
            let edits = past.into_iter().map(|edit| {
                let names = edit
                    .touched
                    .iter()
                    .map(|own| name_of_touched(own, document));
                let touched = connections::touched_words(names.collect(), edit.touched_in_all);
                (edit, touched)
            });
            KnownPast {
                version,
                edits: edits.collect(),
            }
        });
        &self.known_past.insert(known).edits
    }

    /// Отменяет работу программы. Не вышло — причина остаётся в её карточке, пока не удастся следующая отмена.
    fn revert_connector(&mut self, connector: &ConnectorId, edit: Revision, reach: Reach) {
        let door = self.door_view();
        let variant = self.controller.variant();
        let edits = self.standing_edits(&door, connector);
        let mut works = vec![(edit, reach)];
        if reach == Reach::FromHereOn {
            // Ядро снимает следующие правки того же подключения. Приходила программа не раз — у каждого своё начало.
            let later = edits.iter().map(|(own, _)| own);
            let later = later.filter(|own| own.revision >= edit);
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

    /// Просьба владельца. Окно не ждёт: то, что просьба отнимает, отнято сразу, а итог придёт позже
    /// ([`take_door_answers`](Self::take_door_answers)).
    fn ask_door(&mut self, action: DoorAction) {
        let seen = self.state.settings.connections.seen;
        match self.door.ask(action, seen) {
            Asked::Ready(answer) => self.door_answered(answer),
            Asked::Pending(pending) => self.door_asked.push_back(pending),
        }
    }

    /// Раз в кадр: чем кончились просьбы о списке. Идут они по порядку, как просили.
    fn take_door_answers(&mut self) {
        while let Some(answer) = self.door_asked.front().and_then(|asked| asked.ready()) {
            self.door_asked.pop_front();
            self.door_answered(answer);
        }
    }

    /// Секрет в ответе показывают один раз, а отказ остаётся на странице, пока не удастся следующая просьба.
    fn door_answered(&mut self, answer: Result<DoorAnswer, DoorError>) {
        let page = &mut self.state.settings.connections;
        page.problem = answer.as_ref().err().map(ToString::to_string);
        if let Ok(DoorAnswer::Secret { connector, secret }) = answer {
            page.open = Some(connector.clone());
            page.secret = Some(NewSecret { connector, secret });
        }
    }

    /// Добавляет папку к правам программы.
    pub(super) fn open_folder_to(&mut self, connector: &ConnectorId, folder: &Path) {
        let view = self.door.view();
        // Папки берут из только что прочитанного списка, а не из того, что был на странице до выбора.
        self.state.settings.connections.seen = Some(view.revision);
        let mut known = view.connectors.into_iter();
        let Some(known) = known.find(|known| known.connector.id == *connector) else {
            return;
        };
        // Папка принадлежит программе, какими бы ни были её права: что она открывает, решает ядро.
        let folder = folder.display().to_string();
        let mut folders = known.connector.folders;
        if !folders.contains(&folder) {
            folders.push(folder);
        }
        self.ask_door(DoorAction::SetFolders {
            connector: connector.clone(),
            folders,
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
        wake_after(ui.ctx(), every);
        let allow_for = self.workspace.settings().door.allow_for();
        let variants = self.controller.variants();
        let answered =
            connections::show_question(ui, &self.config, &questions, variants, allow_for);
        if let Some((question, answer)) = answered {
            let asked = self.door.carry_out(DoorAction::Answer { question, answer });
            // Пока человек читал, срок мог выйти: программа спросит снова.
            if asked.is_err() {
                self.state.notify("Too late: the program will ask again.");
            }
        }
    }

    /// Открывает другой проект по просьбе чужой программы, тем же путём, что и по просьбе человека.
    fn change_project(
        &mut self,
        next: Next,
        leaving: Leaving,
        context: &Context,
    ) -> Result<(), Refusal> {
        if let Some(busy) = self.busy_with(context) {
            return Err(busy_with(busy));
        }
        self.apply_save_event(coming(next, leaving))
    }
}
