//! Единственное место, где решают, что копия больше не нужна.
//!
//! Копия бывает последним, что есть у человека, и убрать её зря нельзя ни исправить, ни вернуть. Поэтому оснований ровно два: он сам сказал «не сохранять»
//! ([`SafePlaces::are_declined`]), или доказано, что вся работа копии лежит в другом месте, которое проживёт не меньше. Сменили проект, закрыли окно, не дождались диска, не разобрали
//! отметку — это не отказ и не доказательство: копия остаётся.
//!
//! Порядок у доказательства один, от медленного к быстрому: сколько проживёт диск; дошёл ли до него сам файл; что в файле лежит. Последним тот, кто убирает, смотрит, та ли это копия,
//! которую он держит. Ответ «не знаю» на любом шаге — это «нет».
use super::{KeptCopy, SafePlaces, in_time::within};
use crate::project_file::{OwnFile, WorkMarks};
use kernel::ProjectTurn;
use std::{path::Path, sync::Arc};

/// «Вся работа `work` проекта `turn` лежит вот здесь». Сказано это в миг записи; так ли оно и теперь, знает только диск.
#[derive(Debug, Clone)]
pub(super) struct Claim {
    turn: ProjectTurn,
    work: WorkMarks,
    place: Where,
}

/// Чем это место приходится проекту.
#[derive(Debug, Clone)]
enum Where {
    /// Его собственный файл: сюда работу просили записать, и копии отслужили все.
    OwnFile(Arc<OwnFile>),
    /// Ещё одна копия. Прежнюю свою она заменяет, а спасённую — нет: какой человек её открыл, такой она и лежит, пока он не сохранит проект.
    Copy(KeptCopy),
}

impl Claim {
    pub fn in_file(turn: ProjectTurn, work: WorkMarks, file: &Arc<OwnFile>) -> Self {
        Self {
            turn,
            work,
            place: Where::OwnFile(Arc::clone(file)),
        }
    }

    pub fn in_copy(turn: ProjectTurn, copy: &KeptCopy) -> Self {
        Self {
            turn,
            work: copy.work().clone(),
            place: Where::Copy(copy.clone()),
        }
    }

    pub const fn turn(&self) -> ProjectTurn {
        self.turn
    }

    /// Файл проекта, если речь о нём, а не о копии.
    pub fn own_file(&self) -> Option<&Path> {
        match &self.place {
            Where::OwnFile(file) => Some(file.real()),
            Where::Copy(_) => None,
        }
    }

    fn real(&self) -> &Path {
        match &self.place {
            Where::OwnFile(file) => file.real(),
            Where::Copy(copy) => copy.file().real(),
        }
    }

    /// Стоит ли доказывать: по отметкам это место заменяет копию. Диска не касается.
    pub fn may_replace(&self, copy: &KeptCopy) -> bool {
        let is_rescued = matches!(self.place, Where::Copy(_)) && copy.is_rescued();
        !is_rescued && copy.file().real() != self.real() && self.work.cover_all(copy.work())
    }

    /// Доказано ли, что копия лишняя. Спрашивают, уже держа её, поэтому дольше срока не ждут: зависший диск — это не «да».
    pub fn replaces(&self, copy: &KeptCopy, places: &SafePlaces) -> bool {
        self.may_replace(copy) && self.is_proven(places, Some(copy.path()))
    }

    /// То же о работе `known`, копии которой у проекта нет: её оставил один из прошлых запусков или ещё не положили. Сколько проживёт та копия, неизвестно, поэтому это место обязано
    /// пережить и перезагрузку.
    pub fn holds(&self, known: &WorkMarks, places: &SafePlaces) -> bool {
        self.work.cover_all(known) && self.is_proven(places, None)
    }

    /// Лежит ли здесь вся названная работа и проживёт ли это место не меньше, чем файл `beside`: о нём тогда можно больше не напоминать.
    pub fn outlasts(&self, beside: &Path, places: &SafePlaces) -> bool {
        self.is_proven(places, Some(beside))
    }

    fn is_proven(&self, places: &SafePlaces, spare: Option<&Path>) -> bool {
        let (claim, places, patience) = (self.clone(), places.clone(), places.answer_within());
        let spare = spare.map(Path::to_owned);
        let proving =
            move || places.outlives(claim.real(), spare.as_deref()) && claim.is_in_place(&places);
        within(&|| patience, proving).unwrap_or(false)
    }

    /// То ли лежит на этом месте, что мы там оставили. Копии мало лежать: прежнюю она заменит, только если и найдут, и предложат потом её.
    fn is_in_place(&self, places: &SafePlaces) -> bool {
        match &self.place {
            Where::OwnFile(file) => file.is_as_we_left(),
            Where::Copy(copy) => {
                places.is_unanswered(copy.work())
                    && places.finds_again(copy.path())
                    && copy.is_in_place()
            }
        }
    }
}
