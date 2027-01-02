//! Запись по просьбе человека: есть ли что писать, куда и чем она кончилась.
//!
//! Счёт выданных номеров дописывают молча и отдельно от документа. Объект завели и отменили — содержимое прежнее, сохранять человеку
//! нечего, а номер другой клиент уже видел: после открытия файла он не должен достаться новому объекту. Человек этой записи не
//! просил, поэтому о ней не говорят, отказ её не повторяют, а файл, который успела поменять другая программа, не трогают.
use super::{
    PendingIntent, Person, ProjectDesk, SaveEvent,
    parting::{Consents, Waiting},
};
use crate::{
    editor::{AutosaveScope, SaveState},
    project_file::NotStored,
    saving::SaveReason,
    session::project::{
        ChosenFile, Destination, Ended, NotBegun, NotNext, SilentDisk, StoreError, ThenWhat, Where,
    },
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

/// Началась ли запись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Begun {
    Now,
    /// Файл уже пишут. Кончат — можно начать.
    IsBusy,
    /// Писать нечего или некуда.
    No,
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
    /// Писаря не стало. Такого не бывает, пока программа цела, но ждать его ответа вечно нельзя: всем, кто ждал, говорят «не вышло», и больше ничего не обещают.
    pub(super) fn lose_the_scribe(&mut self, events: &mut Vec<SaveEvent>) {
        if std::mem::replace(&mut self.has_no_scribe, true) {
            return;
        }
        self.to_take = None;
        events.push(SaveEvent::SavingStopped);
        self.return_to_question();
    }

    /// Сохраняет проект туда, где он живёт. Негде — спрашивает место.
    pub fn save(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        if self.has_no_scribe {
            events.push(SaveEvent::SavingStopped);
            return;
        }
        if person.view().is_writing {
            self.save_next(Where::Home, person);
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

    /// Сохраняет проект туда, куда укажет человек. Идёт другая запись — эта начнётся следом.
    pub fn save_as(&mut self, person: &mut dyn Person, events: &mut Vec<SaveEvent>) {
        if self.has_no_scribe {
            events.push(SaveEvent::SavingStopped);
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
        // Диск, который уже не ответил, ради одного счёта второй раз не ждут.
        let may_count = is_behind && !self.is_disk_silent;
        if is_counting || may_count && self.start_write(person, events, Purpose::Counter) {
            self.after_write = Some(Waiting::judging(intent));
        } else {
            self.carry_out((intent, Consents::NothingToLose), person, events);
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
        if self.has_no_scribe {
            events.push(SaveEvent::SavingStopped);
            return false;
        }
        if self.location.is_some() {
            return self.start_or_wait(Destination::OwnFile, person, purpose);
        }
        let Some(chosen) = self.chosen.clone() else {
            events.push(SaveEvent::SaveUnavailable);
            return false;
        };
        self.start_or_wait(chosen.destination(), person, purpose)
    }

    /// Диск под файлом молчит. Окно хотели закрыть — держать его он больше не вправе, и решает человек. Остальным просьбам возвращают вопрос.
    pub(super) fn is_silent(&mut self, silent: SilentDisk, events: &mut Vec<SaveEvent>) {
        let SilentDisk { spot, kept, then } = silent;
        let path = spot.path().to_owned();
        let closes = |waiting: &mut Waiting| waiting.intent == PendingIntent::CloseWindow;
        if then == ThenWhat::LetsGo && self.after_write.take_if(closes).is_some() {
            events.push(SaveEvent::DiskHoldsTheWindow { path, kept });
            return;
        }
        events.push(SaveEvent::DiskIsSilent { path, kept });
        if then == ThenWhat::LetsGo {
            self.return_to_question();
        }
    }

    /// Отдаёт просьбу писарю: он возьмётся за неё, как только кончится нынешняя запись, и кадра для этого не ждёт.
    fn save_next(&self, to: Where, person: &mut dyn Person) {
        if self.after_write.is_some() {
            // Расставание продолжается: в эту запись попадёт всё, что чужие успели.
            self.host.refuse_edits(NoEdits::Parting);
        }
        self.scribe.save_next(person.save_next(to));
    }

    /// Просьба дождалась очереди, а записью не стала.
    pub(super) fn has_not_begun(
        &mut self,
        why: NotNext,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        match why {
            NotNext::NeedsPlace => self.save_as(person, events),
            NotNext::Busy | NotNext::Crashed => {
                events.push(SaveEvent::SaveUnavailable);
                self.return_to_question();
            }
            NotNext::AlreadyRefused | NotNext::Replaced => self.return_to_question(),
        }
    }

    /// Человек просил сохранить, а файл в этот самый миг уже пишут: его запись начнётся следом. Остальным ждать незачем.
    fn start_or_wait(&self, to: Destination, person: &mut dyn Person, purpose: Purpose) -> bool {
        match self.start_write_to(to, person, purpose) {
            Begun::Now => true,
            Begun::IsBusy if purpose == Purpose::User => {
                self.save_next(Where::Home, person);
                true
            }
            Begun::IsBusy | Begun::No => false,
        }
    }

    /// Пишет документ сюда. Сорвавшийся Save As не уводит проект с прежнего места: файл станет своим после удачной записи.
    fn start_write_to(&self, to: Destination, person: &mut dyn Person, purpose: Purpose) -> Begun {
        if self.has_no_scribe {
            // Начатую запись было бы некому кончить, и файл остался бы занят навсегда.
            return Begun::No;
        }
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
                Err(NotBegun::Busy) => return Begun::IsBusy,
                Err(NotBegun::NoFile | NotBegun::Replaced) => None,
            },
        };
        match begun {
            Some(saving) => {
                self.scribe.write(saving, purpose.reason());
                Begun::Now
            }
            None => Begun::No,
        }
    }

    /// Человек выбрал место. Идёт другая запись — эта начнётся сразу за ней: выбирать второй раз его не просят.
    pub(super) fn write_to_chosen(&mut self, chosen: ChosenFile, person: &mut dyn Person) {
        person.look();
        if person.view().is_writing {
            self.save_next(Where::Chosen(chosen), person);
            return;
        }
        if self.location.is_none() {
            // Прежнего места у проекта нет, поэтому и повтор пойдёт сюда, без нового вопроса.
            self.home.choose(person.view().project, chosen.clone());
            self.chosen = Some(chosen.clone());
        }
        match self.start_write_to(chosen.destination(), person, Purpose::User) {
            Begun::Now => {}
            Begun::IsBusy => self.save_next(Where::Chosen(chosen), person),
            Begun::No => self.return_to_question(),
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
                self.is_disk_silent = false;
                self.location = Some(path.clone());
                events.push(SaveEvent::Saved { path, reason });
                return;
            }
            // Проекта, который писали, больше нет.
            Err(StoreError::Superseded) => return,
            // Об этом человек уже слышал, когда от записи отступались.
            Err(StoreError::Silent) => {
                self.is_disk_silent = true;
                return;
            }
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
