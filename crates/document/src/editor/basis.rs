//! На чём стоит правка: на окончательных ответах расчётов или на том, что сейчас показано.
use super::{CommandError, EditorCommand, controller::apply_one, outcome::DocumentChange};
use crate::model::{knowledge::Knowledge, project::Project};

/// С какими ответами служб правят документ.
#[derive(Clone, Copy)]
pub enum Basis<'a> {
    /// Правку подтверждают. Место упавшего тела, путь камеры и звук, от которых она зависит, обязаны быть посчитаны
    /// окончательно и для этого самого документа, иначе [`CommandError::NotReady`].
    Final(&'a Knowledge),
    /// Правка ложится на то, что видно: пока точного ответа нет, годится прошлый.
    AsShown(&'a Knowledge),
}

/// Правит отдельный документ, у которого нет истории: так просмотр показывает ещё не сделанное, а сессия готовит
/// правку вне замка. Отказ и пустая правка документ не меняют.
pub fn apply_to(
    document: &mut Project,
    command: EditorCommand,
    basis: Basis<'_>,
) -> Result<DocumentChange, CommandError> {
    match basis {
        Basis::AsShown(knowledge) => apply_one(document, command, knowledge),
        Basis::Final(knowledge) => apply_finally(document, command, knowledge),
    }
}

fn apply_finally(
    document: &mut Project,
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let strict = knowledge.for_command(document);
    let mut attempt = document.clone();
    // Звук клипам раздан тем набором, что был раньше: молчать о неуслышанном умеет только этот.
    attempt.tie_together(&strict);
    let result = apply_one(&mut attempt, command, &strict);
    let unanswered = strict.unanswered();
    if !unanswered.is_empty() {
        return Err(CommandError::NotReady(unanswered));
    }
    let change = result?;
    if !change.is_unchanged() {
        attempt.tie_together(knowledge);
        *document = attempt;
    }
    Ok(change)
}

#[cfg(test)]
#[path = "tests/basis.rs"]
mod tests;
