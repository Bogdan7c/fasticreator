//! Взгляд в файл, прежде чем сказать «сохранять нечего» или молча расстаться с проектом: лежит ли работа там на самом деле.
use super::{
    super::StillThere, InFile, PendingIntent, Person, ProjectDesk, SaveEvent, parting::Question,
    writing::Purpose,
};
use crate::editor::SaveState;

/// Ради чего смотрят в файл.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Checking {
    /// Человек просил сохранить, а правок нет.
    ToSave,
    /// С проектом расстаются, и терять, насколько известно, нечего.
    ToLeave(PendingIntent),
}

impl ProjectDesk {
    /// С чем расстанутся, когда посмотрят в файл.
    pub(super) const fn checked_to_leave(&self) -> Option<PendingIntent> {
        match self.checking {
            Some(Checking::ToLeave(intent)) => Some(intent),
            Some(Checking::ToSave) | None => None,
        }
    }

    /// Терять, насколько известно, нечего. Но «сохранено» — это о файле, а не о памяти: в него сперва заглядывают.
    pub(super) fn check_before_leaving(
        &mut self,
        intent: PendingIntent,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        // Без писаря посмотреть некому, а у проекта без файла и некуда.
        if self.has_no_scribe || self.home.path().is_none() {
            self.finish_with_project(intent, person, events);
            return;
        }
        self.checking = Some(Checking::ToLeave(intent));
        self.scribe.check_file();
    }

    /// В файл посмотрели. Работы там не оказалось — дальше она такая же несохранённая, как любая правка.
    pub(super) fn follow_checked(
        &mut self,
        there: StillThere,
        person: &mut dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        // Пока смотрели, человек захотел другого.
        let Some(why) = self.checking.take() else {
            return;
        };
        let is_saved = person.save_state() == SaveState::Saved;
        match (why, there) {
            (Checking::ToSave, StillThere::Yes) if is_saved => {
                // Человеку записывать нечего, а счёт номеров в файле мог и отстать.
                if self.has_file() && person.view().has_unkept_numbers {
                    self.start_write(person, events, Purpose::Counter);
                }
                events.push(SaveEvent::NothingToSave);
            }
            // Пока смотрели, вышла ещё одна правка: раз человек просил сохранить, пишут и её.
            (Checking::ToSave, StillThere::Yes) => {
                self.start_write(person, events, Purpose::User);
            }
            // Писарь уже пишет сам: окно для этого не нужно.
            (Checking::ToSave, StillThere::No) => {}
            (Checking::ToLeave(intent), StillThere::Yes)
                if InFile::from(person.save_state()) == InFile::Whole =>
            {
                self.finish_with_project(intent, person, events);
            }
            // О том, чего в файле нет, судят заново.
            (Checking::ToLeave(intent), _) => self.request(intent, person, events),
        }
    }

    /// Смотреть в файл больше некому. Не узнали — решает человек.
    pub(super) fn give_up_checking(&mut self) {
        if let Some(Checking::ToLeave(intent)) = self.checking.take() {
            self.question = Some(Question::about(intent));
        }
    }
}
