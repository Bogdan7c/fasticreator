//! Запись по просьбе человека: есть ли что писать, куда и чем она кончилась.
//!
//! Счёт выданных номеров дописывают молча и отдельно от документа. Объект завели и отменили — содержимое прежнее, сохранять человеку
//! нечего, а номер другой клиент уже видел: после открытия файла он не должен достаться новому объекту. Человек этой записи не
//! просил, поэтому о ней не говорят, отказ её не повторяют, а файл, который успела поменять другая программа, не трогают.
use super::{PendingIntent, Person, ProjectDesk, SaveEvent, parting::Waiting};
use crate::{
    editor::{AutosaveScope, SaveState},
    project_file::NotStored,
    saving::SaveReason,
    session::project::{ChosenFile, Destination, Ended, NotBegun, StoreError},
};
use kernel::NoEdits;
use std::path::PathBuf;

/// Ради чего пишут файл.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    /// Попросил человек.
    User,
    /// С проектом расстаются, а он сохраняет себя сам.
    Autosave,
    /// Работа человека уже в файле, и остался один счёт номеров.
    Counter,
}

impl Purpose {
    /// Что берут в файл без просьбы. `None` — попросил человек, и пишут всё.
    const fn autosave_scope(self) -> Option<AutosaveScope> {
        match self {
            Self::User => None,
            Self::Autosave => Some(AutosaveScope::Everything),
            Self::Counter => Some(AutosaveScope::Counter),
        }
    }

    const fn reason(self) -> SaveReason {
        match self {
            Self::User => SaveReason::User,
            Self::Autosave | Self::Counter => SaveReason::Autosave,
        }
    }
}

impl SaveEvent {
    pub(super) const fn saved_for_person(path: PathBuf) -> Self {
        Self::Saved {
            path,
            reason: SaveReason::User,
        }
    }
}

impl ProjectDesk {
    /// Сохраняет проект туда, где он живёт. Негде — спрашивает место.
    pub fn save(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        if person.view().is_writing {
            events.push(SaveEvent::AlreadySaving);
            return;
        }
        if person.save_state() == SaveState::Saved && !self.home.has_unkept_view() {
            // Человеку записывать нечего, а счёт номеров в файле мог и отстать.
            if self.has_file() && person.view().has_unkept_numbers {
                self.start_write(person, events, Purpose::Counter);
            }
            events.push(SaveEvent::NothingToSave);
            return;
        }
        if self.has_file() {
            self.start_write(person, events, Purpose::User);
            return;
        }
        self.save_as(person, events);
    }

    /// Сохраняет проект туда, куда укажет человек.
    pub fn save_as(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        if person.view().is_writing {
            events.push(SaveEvent::AlreadySaving);
            return;
        }
        self.ask_where_to_save(person, events);
    }

    /// Спрашивает, куда записать проект. Спасённой работе предлагают то самое место, где она жила.
    pub(super) fn ask_where_to_save(
        &mut self,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        person.ask_where_to_save(self.home.lives_at().as_deref());
        self.follow_choice(person, events);
    }

    /// Терять человеку нечего: дописывает счёт, если он отстал, и делает то, о чём просили.
    pub(super) fn finish_with_project(
        &mut self,
        intent: PendingIntent,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        let is_behind = self.has_file() && person.view().has_unkept_numbers;
        let is_counting = person.view().is_counting;
        if is_counting || is_behind && self.start_write(person, events, Purpose::Counter) {
            self.after_write = Some(Waiting::judging(intent));
        } else {
            self.carry_out(intent, person, events);
        }
    }

    /// Начинает запись туда, где проект живёт. `false` — не началась, и почему, сказано событием.
    pub(super) fn start_write(
        &mut self,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
        purpose: Purpose,
    ) -> bool {
        self.follow_home(events);
        if self.location.is_some() {
            return self.start_write_to(Destination::OwnFile, person, events, purpose);
        }
        let Some(chosen) = self.chosen.clone() else {
            events.push(SaveEvent::SaveUnavailable);
            return false;
        };
        self.start_write_to(chosen.destination(), person, events, purpose)
    }

    /// Пишет документ сюда. Сорвавшийся Save As не уводит проект с прежнего места: файл станет своим после удачной записи.
    fn start_write_to(
        &self,
        to: Destination,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
        purpose: Purpose,
    ) -> bool {
        if self.after_write.is_some() {
            // Расставание продолжается: в эту запись попадёт всё, что чужие успели.
            self.host.refuse_edits(NoEdits::Parting);
        }
        let is_own = matches!(to, Destination::OwnFile);
        let begun = match purpose.autosave_scope() {
            Some(scope) if is_own => person.begin_autosave(scope),
            // Файла ещё нет, и счёту отставать не от чего.
            _ if purpose == Purpose::Counter => None,
            _ => match person.begin_save(to) {
                Ok(saving) => Some(saving),
                Err(NotBegun::Busy) if purpose == Purpose::User => {
                    events.push(SaveEvent::AlreadySaving);
                    None
                }
                Err(NotBegun::Busy | NotBegun::NoFile | NotBegun::Replaced) => None,
            },
        };
        let is_begun = begun.is_some();
        if let Some(saving) = begun {
            self.scribe.write(saving, purpose.reason());
        }
        is_begun
    }

    /// Человек выбрал место. Идёт другая запись — эта начнётся сразу за ней: выбирать второй раз его не просят.
    pub(super) fn write_to_chosen(
        &mut self,
        chosen: ChosenFile,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        person.look();
        if person.view().is_writing {
            self.late = Some(chosen);
            return;
        }
        if self.location.is_none() {
            // Прежнего места у проекта нет, поэтому и повтор пойдёт сюда, без нового вопроса.
            self.home.choose(chosen.clone());
            self.chosen = Some(chosen.clone());
        }
        let to = chosen.destination();
        if !self.start_write_to(to, person, events, Purpose::User) {
            self.return_to_question();
        }
    }

    pub(super) fn write_late(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        if !person.view().is_writing
            && let Some(chosen) = self.late.take()
        {
            self.write_to_chosen(chosen, person, events);
        }
    }

    /// Запись кончилась, и ядро об этом уже знает.
    pub(super) fn follow_ended(&mut self, ended: Ended, events: &mut Vec<SaveEvent>) {
        let Ended {
            spot,
            is_at_home,
            reason,
            is_counter,
            stored,
        } = ended;
        let path = spot.path().to_owned();
        let has_moved = self.home.path().as_ref() != Some(&path);
        let why = match stored {
            // О счёте номеров человек не просил и не слышит. А проект за это время могли сменить: его файл — уже не наш.
            Ok(()) if is_counter || has_moved => return,
            Ok(()) => {
                self.location = Some(path.clone());
                events.push(SaveEvent::Saved { path, reason });
                return;
            }
            // Проекта, который писали, больше нет.
            Err(StoreError::Superseded) => return,
            Err(StoreError::NotStored(why)) => why,
        };
        if is_counter {
            eprintln!("Счёт номеров в {} не записан: {why:?}", path.display());
            return;
        }
        if is_at_home && has_moved {
            // Пока писали, проект записали в другой файл. До прежнего места ему дела больше нет, и спрашивать о нём нечего.
            return;
        }
        let trouble = why.trouble();
        match (trouble, why) {
            (Some(trouble), _) => self.is_stuck_at(spot, trouble, reason),
            (None, NotStored::File(error)) => events.push(SaveEvent::WriteFailed { path, error }),
            (
                None,
                NotStored::Counter(_) | NotStored::OpenElsewhere | NotStored::LockUnreadable,
            ) => {}
        }
    }
}
