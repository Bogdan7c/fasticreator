//! Как правка становится частью проекта: вместе с порядком, который она за собой оставляет, и с номерами всего, что она
//! создала.
//!
//! Правку готовят на копии документа. Если её номера тем временем достались правке соседнего снимка, готовят заново:
//! двух объектов с одним номером в проекте не бывает.
use super::{CommandError, EditorCommand, applying::apply_one, outcome::DocumentChange};
use crate::model::{
    knowledge::Knowledge,
    project::{Place, Project},
};

/// Документ после правки, готовый стать следующей версией.
pub(super) struct Prepared {
    pub(super) document: Project,
    pub(super) change: DocumentChange,
}

/// Выполняет команду над копией документа и подтверждает её номера.
pub(super) fn prepare(
    document: &Project,
    place: Place,
    command: &EditorCommand,
    knowledge: &Knowledge,
) -> Result<Prepared, CommandError> {
    debug_assert!(
        !document.has_unconfirmed_numbers(),
        "поверх неподтверждённого не подтвердить никогда"
    );
    loop {
        let mut attempt = document.clone();
        let change = carry_out(&mut attempt, place, command.clone(), knowledge)?;
        if attempt.confirm_numbers().is_ok() {
            return Ok(Prepared {
                document: attempt,
                change,
            });
        }
    }
}

/// Вся правка целиком: сама команда и порядок после неё. Пробный прогон и применение идут отсюда, поэтому не расходятся.
pub(super) fn carry_out(
    document: &mut Project,
    place: Place,
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let before = document.clone();
    let change = apply_one(document, place, command, knowledge)?;
    if !change.is_unchanged() {
        document.tie_together(knowledge);
        tidy_after(document, place, &before, knowledge);
    }
    Ok(change)
}

/// Наводит порядок после законченной правки: середины графики остаются серединами, а дорожки, которые она опустошила,
/// уходят. Пока правка ещё под рукой, этого не делают: дорожки не исчезают на ходу.
///
/// Производное к этому времени уже на местах, поэтому [`Project::rejoin`] отсюда звать нельзя: при сравнении оно не
/// считается, и копиям графики вернулись бы прежние ручки.
pub(super) fn tidy_after(
    document: &mut Project,
    place: Place,
    before: &Project,
    knowledge: &Knowledge,
) {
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
}
