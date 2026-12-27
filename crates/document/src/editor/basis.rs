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
    let edited = carry_out(document, place, command, basis)?;
    *document = edited.document;
    Ok(edited.change)
}

#[cfg(test)]
#[path = "tests/basis.rs"]
mod tests;
