//! Счёт выданных номеров в готовом файле. Поднимают только его: остальное в файле остаётся как было.
use super::{
    ProjectRecord, ProjectWriter, SavedFile,
    atomic::{Over, put},
    encode,
    error::{LoadError, WriteError},
    read::{Decoded, read_record},
};
use crate::model::project::Project;
use std::path::Path;

/// Почему счёт остался прежним. Самому проекту это не вредит.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CounterError {
    /// Файл уже не тот, что был у редактора: его поменяла другая программа. Записать поверх — потерять чужую работу.
    Changed,
    /// Файл прежней версии. Стать новым он должен по просьбе человека, а не сам: старый редактор его больше не откроет.
    Older,
    Unreadable(LoadError),
    Unwritable(WriteError),
}

/// Записывает в файл `path`, что счёт дошёл до `reached`. `known` — документ, который в этом файле лежит, насколько знает
/// редактор.
pub fn raise_counter(
    path: &Path,
    (known, reached): (&Project, u64),
    writer: &dyn ProjectWriter,
) -> Result<SavedFile, CounterError> {
    let (decoded, print) = read_record(path).map_err(CounterError::Unreadable)?;
    let Decoded {
        document,
        identity,
        view,
        is_current_version,
    } = decoded;
    if !is_current_version {
        return Err(CounterError::Older);
    }
    if document != *known {
        return Err(CounterError::Changed);
    }
    // Другое окно могло уйти дальше, а назад счёт не идёт.
    let reached = reached.max(document.free_number());
    let record = ProjectRecord::of_project(&document, identity).seen_as(view);
    let bytes = encode(record.counted_to(reached)).map_err(CounterError::Unwritable)?;
    // Заменяют ровно то, что сейчас прочли. Файл убрали — ради одного счёта его не воскрешают.
    put(&bytes, path, Over::Present(print), writer).map_err(CounterError::Unwritable)
}
