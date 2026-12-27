//! Как правка становится частью проекта: вместе с номерами всего, что она создала.
//!
//! Правку готовят на копии документа. Если её номера тем временем достались правке соседнего снимка, готовят заново:
//! двух объектов с одним номером в проекте не бывает.
use super::{CommandError, EditorCommand, controller::apply_one, outcome::DocumentChange};
use crate::model::{knowledge::Knowledge, project::Project};

/// Выполняет команду и подтверждает её. Отказ документа не трогает.
pub(super) fn apply_confirmed(
    document: &mut Project,
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    debug_assert!(
        !document.has_unconfirmed_numbers(),
        "поверх неподтверждённого не подтвердить никогда"
    );
    loop {
        let mut attempt = document.clone();
        let change = apply_one(&mut attempt, command.clone(), knowledge)?;
        if attempt.confirm_numbers().is_ok() {
            *document = attempt;
            return Ok(change);
        }
    }
}
