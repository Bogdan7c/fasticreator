//! На чём стоит правка: на окончательных ответах расчётов или на том, что сейчас показано.
use super::{
    CommandError, EditorCommand,
    batch::Batch,
    outcome::DocumentChange,
    publish::{Edited, Prepared, carry_out},
};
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

/// То же для пакета: команды зовёт `commands`, слова отказа и рассказ о пакете у него свои. Снимок остаётся прежним.
pub fn apply_batch_to<T, E: From<CommandError>>(
    snapshot: &Project,
    place: Place,
    basis: Basis<'_>,
    commands: impl FnOnce(&mut Batch) -> Result<T, E>,
) -> Result<(Edited, T), E> {
    Prepared::rehearsed(snapshot, place, basis, commands)
}

#[cfg(test)]
#[path = "tests/basis.rs"]
mod tests;
