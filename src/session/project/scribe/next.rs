//! Просьба сохранить, которую нажали посреди другой записи: чего она ждёт, сколько и чем кончается.
use super::{
    super::{
        home::NotBegun,
        in_turn::{NextSave, Where},
        names::Destination,
    },
    Desk, Told,
};
use crate::saving::SaveReason;

/// Почему просьба, которая ждала очереди, записью не стала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotNext {
    /// Сорвалось то, о чём человек просил и раньше, и ответ он уже слышит.
    AlreadyRefused,
    /// У проекта нет файла: место спросят у человека.
    NeedsPlace,
    /// Проекта, о котором просили, больше нет.
    Replaced,
    /// Файл всё это время пишет другая программа.
    Busy,
    /// Писарь споткнулся раньше, чем начал.
    Crashed,
}

impl Desk {
    /// Сохраняет то, о чём просили посреди прежней записи. Что лежит на месте файла, сверят ещё раз, перед самой заменой: пока просьба ждала, он мог стать и чужим.
    pub(super) fn save_next(&mut self, next: NextSave) {
        let NextSave {
            to,
            about,
            view,
            cause,
            asked_at,
        } = next;
        if self.home.turn() != about {
            (self.tell)(Told::NotNext(NotNext::Replaced));
            return;
        }
        let to = match to {
            Where::Chosen(chosen) => {
                // Прежнего места у проекта нет — и повтор пойдёт сюда.
                self.home.choose(about, chosen.clone());
                Some(chosen.destination())
            }
            // Сорвалось то, посреди чего он и просил. Второй ответ о том же ни к чему.
            Where::Home if self.refused_the_person_at.is_some_and(|at| at >= asked_at) => {
                (self.tell)(Told::NotNext(NotNext::AlreadyRefused));
                return;
            }
            Where::Home => match (self.home.path(), self.home.chosen()) {
                (Some(path), _) if self.is_all_in_file() => {
                    (self.tell)(Told::AllInFile(path));
                    return;
                }
                (Some(_), _) => Some(Destination::OwnFile),
                (None, chosen) => chosen.map(|chosen| chosen.destination()),
            },
        };
        let Some(to) = to else {
            (self.tell)(Told::NotNext(NotNext::NeedsPlace));
            return;
        };
        // Писать файл может и чужая программа: её записи срок тот же, и кончится он сам. Страховочные копии тем временем ложатся.
        let begun = self.by_hand(
            move |hand| {
                let home = &hand.home;
                home.begin_save_in_turn(&hand.host, &to, about, Some(view), &cause)
            },
            |_| false,
        );
        let why = match begun {
            Some(Ok(saving)) => {
                self.write(saving, SaveReason::User);
                return;
            }
            Some(Err(NotBegun::Busy)) | None => NotNext::Busy,
            Some(Err(NotBegun::NoFile)) => NotNext::NeedsPlace,
            Some(Err(NotBegun::Replaced)) => NotNext::Replaced,
        };
        (self.tell)(Told::NotNext(why));
    }

    fn is_all_in_file(&self) -> bool {
        !self.home.has_work(&self.host) && !self.home.has_unkept_view()
    }
}
