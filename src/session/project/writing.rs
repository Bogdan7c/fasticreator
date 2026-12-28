//! Запись проекта в файл тем потоком, который о ней попросил. Окно пишет в своём потоке, чтобы не замирать: у него для этого
//! `SaveFlow`.
use super::ProjectHome;
use crate::{
    editor::{AutosaveBegin, AutosaveScope},
    project_file::{
        AtomicProjectWriter, CounterError, ProjectRecord, WriteError, raise_counter, save_document,
    },
};
use kernel::{Cause, Host};
use std::path::Path;

/// Почему проект не лёг в файл.
#[derive(Debug, thiserror::Error)]
pub enum NotWritten {
    #[error("the file is being written already")]
    Busy,
    /// Пока писали, открыли другой проект. Файл прежнего при этом цел и полон.
    #[error("another project was opened meanwhile")]
    Replaced,
    #[error("the file cannot be written: {0:?}")]
    File(WriteError),
    #[error("the counter of numbers cannot be written: {0:?}")]
    Counter(CounterError),
}

/// Пишет подтверждённое, без чьих-либо жестов.
pub fn write(host: &Host, home: &ProjectHome, path: &Path, cause: Cause) -> Result<(), NotWritten> {
    let moving = home.starts_moving(path);
    let begin = host.begin_save(home.target(path), cause);
    let begin = begin.ok_or(NotWritten::Busy)?;
    let record = ProjectRecord::of_project(&begin.snapshot, begin.identity);
    let record = record.seen_as(home.view());
    let saved = save_document(record, path, &AtomicProjectWriter::new()).map_err(|error| {
        host.fail_save(begin.ticket);
        NotWritten::File(error)
    })?;
    // Место называют раньше, чем расскажут о записи: окно спросит о нём сразу.
    home.moved(moving);
    if host.complete_save(begin.ticket, saved.written_at) {
        Ok(())
    } else {
        Err(NotWritten::Replaced)
    }
}

/// Дописывает в свой файл то, чего в нём нет: работу или один счёт номеров. У проекта без файла писать некуда.
pub fn autosave(host: &Host, home: &ProjectHome) -> Result<(), NotWritten> {
    let Some(path) = home.path() else {
        return Ok(());
    };
    let writer = AtomicProjectWriter::new();
    let (ticket, written) = match host.begin_autosave(AutosaveScope::Everything) {
        None => return Ok(()),
        Some(AutosaveBegin::Project(begin)) => {
            let record = ProjectRecord::of_project(&begin.snapshot, begin.identity);
            let saved = save_document(record.seen_as(home.view()), &path, &writer);
            let written = saved.map(|saved| saved.written_at);
            (begin.ticket, written.map_err(NotWritten::File))
        }
        Some(AutosaveBegin::Counter(begin)) => {
            let raised = raise_counter(&path, (&begin.in_file, begin.reached), &writer);
            (begin.ticket, raised.map_err(NotWritten::Counter))
        }
    };
    match written {
        // Проект успели сменить — файл прежнего цел, и рассказывать об этом некому.
        Ok(written_at) => {
            host.complete_save(ticket, written_at);
            Ok(())
        }
        Err(why) => {
            host.fail_save(ticket);
            Err(why)
        }
    }
}
