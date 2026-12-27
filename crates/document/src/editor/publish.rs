//! Как правка становится частью проекта: вместе с порядком, который она за собой оставляет, и с номерами всего, что она
//! создала.
//!
//! Правку готовят на копии документа. Если её номера тем временем достались правке соседнего снимка, готовят заново:
//! двух объектов с одним номером в проекте не бывает.
use super::{
    Basis, CommandError, EditorCommand, applying::apply_one, basis::apply_to,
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
pub struct Prepared(Edited);

/// Документ после правки, готовый стать следующей версией.
#[derive(Debug, Clone)]
pub struct Edited {
    pub document: Project,
    pub change: DocumentChange,
}

impl Prepared {
    /// Выполняет команду над копией снимка. Тот же путь, что у [`apply_to`].
    pub fn on(
        snapshot: &Project,
        place: Place,
        command: EditorCommand,
        basis: Basis<'_>,
    ) -> Result<Self, CommandError> {
        debug_assert!(
            !snapshot.has_unconfirmed_numbers(),
            "поверх неподтверждённого не подтвердить никогда"
        );
        let mut document = snapshot.clone();
        let change = apply_to(&mut document, place, command, basis)?;
        Ok(Self(Edited { document, change }))
    }

    /// Как правка называет себя сама.
    pub const fn change(&self) -> &DocumentChange {
        &self.0.change
    }

    /// Закрепляет за правкой её номера. Отказ — их успела занять соседняя, и готовить надо заново.
    ///
    /// Не вышла ли за это время другая версия документа, правка не знает: это сверяет тот, кто выпускает версии.
    pub fn confirm(self) -> Result<Edited, NumbersTaken> {
        let Self(mut edited) = self;
        edited.document.confirm_numbers()?;
        Ok(edited)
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
