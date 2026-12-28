//! Начатая запись проекта: снимок и место, взятые вместе. Файл пишет тот поток, которому её отдали: у окна свой, чтобы оно не
//! замирало, у чужой просьбы — тот, что её принёс.
use super::home::{Destination, NotBegun, ProjectHome};
use crate::{
    editor::{AutosaveScope, CountBegin, SaveTicket},
    model::window_view::WindowView,
    project_file::{
        CounterError, ProjectRecord, ProjectWriter, WriteError, raise_counter, save_document,
    },
};
use kernel::{Cause, Host, ProjectSave};
use std::{path::PathBuf, time::SystemTime};

/// Проекта не держит: пока пишут, он правится дальше.
pub struct Saving {
    pub(super) home: ProjectHome,
    /// Которому проекту принадлежит снимок.
    pub(super) turn: u64,
    pub(super) path: PathBuf,
    pub(super) what: What,
}

pub(super) enum What {
    Project {
        begin: ProjectSave,
        view: WindowView,
    },
    /// Один счёт номеров: человек об этой записи не просил.
    Counter(CountBegin),
}

/// Почему файл не записан. Прежний при этом цел.
#[derive(Debug)]
pub enum StoreError {
    File(WriteError),
    Counter(CounterError),
    /// Пока запись ждала, проект сменили, и файл занял другой.
    Superseded,
}

impl Saving {
    pub const fn ticket(&self) -> SaveTicket {
        match &self.what {
            What::Project { begin, .. } => begin.ticket,
            What::Counter(begin) => begin.ticket,
        }
    }

    pub const fn is_counter(&self) -> bool {
        matches!(self.what, What::Counter(_))
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Пишет файл. Запись после этого обязаны принять: [`ProjectHome::finish`].
    pub fn store(&self, writer: &dyn ProjectWriter) -> Result<SystemTime, StoreError> {
        let _turn = self.home.take_turn(&self.path);
        if self.home.is_taken_from(self) {
            return Err(StoreError::Superseded);
        }
        match &self.what {
            What::Project { begin, view } => {
                let record = ProjectRecord::of_project(&begin.snapshot, begin.identity);
                let record = record.seen_as(*view).with_variants(&begin.variants);
                let saved = save_document(record, &self.path, writer);
                saved
                    .map(|saved| saved.written_at)
                    .map_err(StoreError::File)
            }
            What::Counter(begin) => {
                let known = (&*begin.in_file, begin.reached);
                raise_counter(&self.path, known, writer).map_err(StoreError::Counter)
            }
        }
    }
}

/// Почему проект не лёг в файл.
#[derive(Debug, thiserror::Error)]
pub enum NotWritten {
    #[error("the project has no file yet")]
    NoFile,
    #[error("the file is being written already")]
    Busy,
    /// Пока писали, открыли другой проект. Файл прежнего при этом цел.
    #[error("another project was opened meanwhile")]
    Replaced,
    #[error("the file cannot be written: {0:?}")]
    File(WriteError),
    #[error("the counter of numbers cannot be written: {0:?}")]
    Counter(CounterError),
}

impl From<NotBegun> for NotWritten {
    fn from(why: NotBegun) -> Self {
        match why {
            NotBegun::NoFile => Self::NoFile,
            NotBegun::Busy => Self::Busy,
        }
    }
}

/// Пишет проект прямо сейчас, в этом же потоке: подтверждённое, без чьих-либо жестов.
pub fn write(
    host: &Host,
    home: &ProjectHome,
    to: Destination<'_>,
    cause: Cause,
) -> Result<(), NotWritten> {
    let saving = home.begin_save(host, to, None, cause)?;
    finish(host, home, &saving)
}

/// Дописывает в свой файл то, чего в нём нет: работу или один счёт номеров. У проекта без файла писать некуда.
pub fn autosave(host: &Host, home: &ProjectHome) -> Result<(), NotWritten> {
    let saving = home.begin_autosave(host, AutosaveScope::Everything);
    saving.map_or(Ok(()), |saving| finish(host, home, &saving))
}

fn finish(host: &Host, home: &ProjectHome, saving: &Saving) -> Result<(), NotWritten> {
    let stored = saving.store(home.writer());
    let is_own = home.finish(host, saving, &stored);
    match stored {
        Ok(_) if is_own => Ok(()),
        Ok(_) | Err(StoreError::Superseded) => Err(NotWritten::Replaced),
        Err(StoreError::File(error)) => Err(NotWritten::File(error)),
        Err(StoreError::Counter(error)) => Err(NotWritten::Counter(error)),
    }
}
