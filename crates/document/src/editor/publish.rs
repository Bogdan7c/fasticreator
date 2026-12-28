//! Как правка становится частью проекта: вместе с порядком, который она за собой оставляет, и с номерами всего, что она
//! создала.
//!
//! Правку готовят на копии документа. Если её номера тем временем достались правке соседнего снимка, готовят заново:
//! двух объектов с одним номером в проекте не бывает.
use super::{
    Basis, CommandError, EditorCommand,
    batch::{Batch, Order, ensure_sound},
    outcome::DocumentChange,
};
use crate::model::{
    ids::NumbersTaken,
    knowledge::Knowledge,
    project::{Place, Project},
};

/// Правка, выполненная над снимком документа, пока сам документ идёт дальше. Созданное в ней уже пронумеровано, но номера
/// ничьи: показывать и записывать можно только то, что отдал [`Self::confirm`].
#[derive(Debug, Clone)]
pub struct Prepared {
    edited: Edited,
    leans_on_answers: bool,
}

/// Документ после правки, готовый стать следующей версией.
#[derive(Debug, Clone)]
pub struct Edited {
    pub document: Project,
    pub change: DocumentChange,
}

impl Prepared {
    /// Выполняет команду над копией снимка. Тот же путь, что у [`apply_to`](super::apply_to).
    pub fn on(
        snapshot: &Project,
        place: Place,
        command: EditorCommand,
        basis: Basis<'_>,
    ) -> Result<Self, CommandError> {
        check_snapshot(snapshot);
        let mut batch = Batch::over(snapshot, place, basis)?;
        batch.take(command)?;
        Self::finished(batch)
    }

    /// Пакет, который никто не выпустит: снимок у него может быть и сам из пробы.
    pub(super) fn rehearsed<T, E: From<CommandError>>(
        snapshot: &Project,
        place: Place,
        basis: Basis<'_>,
        commands: impl FnOnce(&mut Batch) -> Result<T, E>,
    ) -> Result<(Edited, T), E> {
        let run = Self::numbered(snapshot, place, basis, commands);
        let (prepared, told) = run.map_err(Halt::into_cause)?;
        Ok((prepared.edited, told))
    }

    /// Выполняет пакет: `commands` зовёт [`Batch::run`] столько раз, сколько у него команд, и следующую собирает по тому,
    /// что создали прошлые. Счёт номеров у снимка может быть уже начат: так две пробы одной правки зовут созданное
    /// одинаково.
    pub(super) fn numbered<T, E: From<CommandError>>(
        snapshot: &Project,
        place: Place,
        basis: Basis<'_>,
        commands: impl FnOnce(&mut Batch) -> Result<T, E>,
    ) -> Result<(Self, T), Halt<E>> {
        let mut batch = Batch::over(snapshot, place, basis)?;
        let told = commands(&mut batch).map_err(|cause| match batch.unanswered() {
            Some(_) => Halt::Waits(cause),
            None => Halt::Refused(cause),
        })?;
        Ok((Self::finished(batch)?, told))
    }

    /// Правка, итог которой собрали сведением документов: команд у неё не было. Правила сверил тот, кто сводил.
    pub(super) const fn joined(document: Project, change: DocumentChange) -> Self {
        Self {
            edited: Edited { document, change },
            leans_on_answers: false,
        }
    }

    fn finished(batch: Batch) -> Result<Self, CommandError> {
        let knowledge = batch.knowledge().clone();
        let edited = batch.finish(Order::Tidied)?;
        Ok(Self {
            edited,
            leans_on_answers: knowledge.was_asked(),
        })
    }

    /// Понадобились ли правке ответы служб. Тогда выпускать её можно, только пока они те же.
    pub(super) const fn leans_on_answers(&self) -> bool {
        self.leans_on_answers
    }

    /// Документ после правки, пока ничей: по нему отвечают на пробный прогон.
    pub const fn document(&self) -> &Project {
        &self.edited.document
    }

    /// Как правка называет себя сама.
    pub const fn change(&self) -> &DocumentChange {
        &self.edited.change
    }

    /// Закрепляет за правкой её номера. Отказ — их успела занять соседняя, и готовить надо заново.
    ///
    /// Не вышла ли за это время другая версия документа, правка не знает: это сверяет тот, кто выпускает версии.
    pub fn confirm(mut self) -> Result<Edited, NumbersTaken> {
        self.claim_numbers()?;
        Ok(self.edited)
    }

    pub(super) fn claim_numbers(&mut self) -> Result<(), NumbersTaken> {
        self.edited.document.confirm_numbers()
    }

    /// Правка, номера которой уже за ней.
    pub(super) fn into_edited(self) -> Edited {
        self.edited
    }
}

/// Почему пакет остановился. Какими словами об этом сказать, решает тот, кто его вёл.
#[derive(Debug)]
pub(super) enum Halt<E> {
    /// Не хватило ответа службы: повторить можно тем же пакетом.
    Waits(E),
    Refused(E),
}

impl<E> Halt<E> {
    pub(super) fn into_cause(self) -> E {
        match self {
            Self::Waits(cause) | Self::Refused(cause) => cause,
        }
    }
}

impl<E: From<CommandError>> From<CommandError> for Halt<E> {
    fn from(cause: CommandError) -> Self {
        match cause {
            CommandError::NotReady(_) => Self::Waits(cause.into()),
            _ => Self::Refused(cause.into()),
        }
    }
}

fn check_snapshot(snapshot: &Project) {
    debug_assert!(
        !snapshot.has_unconfirmed_numbers(),
        "поверх неподтверждённого не подтвердить никогда"
    );
}

/// Правка из одной команды: пакет из неё самой.
pub(super) fn carry_out(
    document: &Project,
    place: Place,
    command: EditorCommand,
    basis: Basis<'_>,
) -> Result<Edited, CommandError> {
    let mut batch = Batch::over(document, place, basis)?;
    batch.take(command)?;
    batch.finish(Order::Tidied)
}

/// Правка заканчивается: наводит порядок в документе, который от неё остался, и сверяет его с правилами. `before` —
/// хранимый документ до неё.
pub(super) fn tidy_after(
    document: &mut Project,
    place: Place,
    before: &Project,
    knowledge: &Knowledge,
) -> Result<(), CommandError> {
    let heard_before = knowledge.hear(before);
    let heard = knowledge.hear(document);
    let mut tidied = heard.clone();
    tidy(&mut tidied, place, &heard_before, knowledge);
    *document = knowledge.store(tidied, (document, &heard));
    ensure_sound(document, before)
}

/// Середины графики остаются серединами, а дорожки, которые правка опустошила, уходят.
///
/// Производное к этому времени уже на местах, поэтому [`Project::rejoin`] отсюда звать нельзя: при сравнении оно не
/// считается, и копиям графики вернулись бы прежние ручки.
pub(super) fn tidy(document: &mut Project, place: Place, before: &Project, knowledge: &Knowledge) {
    // Вид, в котором правили, правка могла и убрать.
    let place = document.nearest_place(place);
    let stood = document.stand_at(place);
    debug_assert!(stood.is_ok(), "место только что проверено");
    let mut earlier = before.clone();
    // Места до правки не было — значит и уезжать в нём было нечему.
    let _ = earlier.stand_at(place);
    document.keep_centered(&earlier, knowledge);
    document.remove_emptied_tracks(&earlier);
    document.stand_back();
    document.drop_unplayed();
}
