//! На чём стоит правка: на окончательных ответах расчётов или на том, что сейчас показано.
use super::{CommandError, EditorCommand, outcome::DocumentChange, publish::carry_out};
use crate::model::{
    knowledge::Knowledge,
    project::{Place, Project},
};

/// С какими ответами служб правят документ.
#[derive(Clone, Copy)]
pub enum Basis<'a> {
    /// Правку подтверждают. Место упавшего тела, путь камеры и звук, от которых она зависит, обязаны быть посчитаны
    /// окончательно и для этого самого документа, иначе [`CommandError::NotReady`].
    Final(&'a Knowledge),
    /// Правка ложится на то, что видно: пока точного ответа нет, годится прошлый.
    AsShown(&'a Knowledge),
}

/// Правит отдельный документ, у которого нет истории, в месте `place`: так делают пробу. Отказ и пустая правка документ не
/// меняют. Правку, которой предстоит стать версией проекта, готовит [`Prepared`](super::Prepared).
pub fn apply_to(
    document: &mut Project,
    place: Place,
    command: EditorCommand,
    basis: Basis<'_>,
) -> Result<DocumentChange, CommandError> {
    match basis {
        Basis::AsShown(knowledge) => carry_out(document, place, command, knowledge),
        Basis::Final(knowledge) => apply_finally(document, place, command, knowledge),
    }
}

fn apply_finally(
    document: &mut Project,
    place: Place,
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    // Тела считают для показанного монтажа, поэтому и сверяют их с чтением этого же места.
    let seen = document.seen_from(place, knowledge);
    let strict = knowledge.for_command(&seen.map_err(CommandError::PlaceGone)?);
    let mut attempt = document.clone();
    let result = carry_out(&mut attempt, place, command, &strict);
    let unanswered = strict.unanswered();
    if !unanswered.is_empty() {
        return Err(CommandError::NotReady(unanswered));
    }
    let change = result?;
    if !change.is_unchanged() {
        *document = attempt;
    }
    Ok(change)
}

#[cfg(test)]
#[path = "tests/basis.rs"]
mod tests;
