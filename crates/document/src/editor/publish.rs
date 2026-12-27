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
    under_sound(document, knowledge, |document, before| {
        let change = apply_one(document, place, command, knowledge)?;
        if !change.is_unchanged() {
            document.tie_together(knowledge);
            tidy(document, place, before, knowledge);
        }
        Ok(change)
    })
}

/// Команда под рукой: порядок после себя она не наводит, это сделает подтверждение. Дорожки не исчезают на ходу.
pub(super) fn carry_out_in_hand(
    document: &mut Project,
    place: Place,
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    under_sound(document, knowledge, |document, _| {
        let change = apply_one(document, place, command, knowledge)?;
        if !change.is_unchanged() {
            document.tie_together(knowledge);
        }
        Ok(change)
    })
}

/// Правка заканчивается: наводит порядок в документе, который от неё остался. `before` — хранимый документ до неё.
pub(super) fn tidy_after(
    document: &mut Project,
    place: Place,
    before: &Project,
    knowledge: &Knowledge,
) {
    let before = knowledge.hear(before);
    let heard = knowledge.hear(document);
    let mut tidied = heard.clone();
    tidy(&mut tidied, place, &before, knowledge);
    *document = knowledge.store(tidied, (document, &heard));
}

/// Правит документ под звуком: место клипа, который под него движется, команде нужно таким, каким его видят. Хранимому
/// документу услышанное не остаётся, поэтому одна и та же команда с одними ответами даёт один итог, что бы ни услышали
/// раньше. Команде достаются документ и он же до правки.
fn under_sound(
    document: &mut Project,
    knowledge: &Knowledge,
    edit: impl FnOnce(&mut Project, &Project) -> Result<DocumentChange, CommandError>,
) -> Result<DocumentChange, CommandError> {
    let before = knowledge.hear(document);
    let mut attempt = before.clone();
    let change = edit(&mut attempt, &before)?;
    if !change.is_unchanged() {
        *document = knowledge.store(attempt, (document, &before));
    }
    Ok(change)
}

/// Середины графики остаются серединами, а дорожки, которые правка опустошила, уходят.
///
/// Производное к этому времени уже на местах, поэтому [`Project::rejoin`] отсюда звать нельзя: при сравнении оно не
/// считается, и копиям графики вернулись бы прежние ручки.
fn tidy(document: &mut Project, place: Place, before: &Project, knowledge: &Knowledge) {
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
