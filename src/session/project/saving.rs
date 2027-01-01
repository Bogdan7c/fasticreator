//! Начатая запись проекта: снимок и место, взятые вместе. Файл пишет тот поток, которому её отдали: у окна свой, чтобы оно не
//! замирало, у чужой просьбы — тот, что её принёс.
use super::{
    home::{NotBegun, ProjectHome},
    names::{Destination, Spot},
    queue::SnapshotNumber,
};
use crate::{
    editor::{CountBegin, SaveTicket},
    model::window_view::WindowView,
    project_file::{
        Consent, CounterError, FileTrouble, NotStored, OwnFile, PreparedFile, ProjectRecord,
        ProjectWriter, WorkMarks, WriteError,
    },
};
use kernel::{Cause, Host, ProjectSave, ProjectTurn};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::SystemTime,
};

/// Проекта не держит: пока пишут, он правится дальше.
pub struct Saving {
    pub(super) home: ProjectHome,
    /// Которому проекту принадлежит снимок.
    pub(super) turn: ProjectTurn,
    /// Пишут туда, где проект жил, когда запись начиналась, а не в новое место.
    pub(super) is_at_home: bool,
    pub(super) number: SnapshotNumber,
    /// Имя, под которым файл знает человек.
    pub(super) path: PathBuf,
    pub(super) file: Arc<OwnFile>,
    pub(super) consent: Consent,
    pub(super) what: What,
}

pub(super) enum What {
    Project {
        /// Все ветки, снятые разом.
        begin: ProjectSave,
        view: WindowView,
        /// Какая работа в снимок вошла.
        marks: WorkMarks,
        /// Текст файла: собирают его один раз.
        file: OnceLock<Result<PreparedFile, WriteError>>,
    },
    /// Один счёт номеров: человек об этой записи не просил.
    Counter(CountBegin),
}

/// Почему файл не записан. Прежний при этом цел.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    NotStored(NotStored),
    /// Запись опоздала: пока она ждала, проект сменили или в этот файл уже легло более новое. Нынешнего это не касается.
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

    /// Куда пишут.
    pub fn spot(&self) -> Spot {
        Spot::known(self.path.clone(), self.file.real().to_owned())
    }

    pub const fn is_at_home(&self) -> bool {
        self.is_at_home
    }

    /// Собирает файл в памяти. Диска не касается: кто ждёт его не дольше срока, зовёт это раньше, чем начинает ждать.
    pub fn prepare(&self) {
        if let What::Project {
            begin,
            view,
            marks,
            file,
        } = &self.what
        {
            // Не собрался — об этом скажет сама запись.
            let _ = prepared(begin, (*view, marks), file);
        }
    }

    /// Пишет файл и рассказывает ядру, чем это кончилось.
    pub fn carry_out(&self, host: &Host, writer: &dyn ProjectWriter) -> Result<(), StoreError> {
        let stored = self.store(writer);
        if !self.home.finish(host, self, &stored) {
            return Err(StoreError::Superseded);
        }
        stored.map(drop)
    }

    /// Пишет файл. Запись после этого обязаны принять: [`ProjectHome::finish`].
    pub(super) fn store(&self, writer: &dyn ProjectWriter) -> Result<SystemTime, StoreError> {
        let turn = self.home.take_turn(self.file.real());
        if turn.has_newer_than(self.number) || self.home.is_taken_from(self) {
            return Err(StoreError::Superseded);
        }
        let stored = match &self.what {
            What::Project {
                begin,
                view,
                marks,
                file,
            } => match prepared(begin, (*view, marks), file) {
                Ok(ready) => self.file.save(ready, self.consent, writer),
                Err(why) => Err(NotStored::File(why.clone())),
            },
            What::Counter(begin) => self.file.count((&begin.in_file, begin.reached), writer),
        };
        if stored.is_ok() {
            turn.holds(self.number);
        }
        stored.map_err(StoreError::NotStored)
    }
}

fn prepared<'a>(
    begin: &ProjectSave,
    (view, marks): (WindowView, &WorkMarks),
    file: &'a OnceLock<Result<PreparedFile, WriteError>>,
) -> &'a Result<PreparedFile, WriteError> {
    file.get_or_init(|| {
        let record = ProjectRecord::of_project(&begin.snapshot, begin.identity);
        let record = record.seen_as(view).marked(marks);
        PreparedFile::of(record.with_variants(&begin.variants))
    })
}

/// Почему проект не лёг в файл.
#[derive(Debug, thiserror::Error)]
pub enum NotWritten {
    #[error("the project has no file yet")]
    NoFile,
    #[error("the file is being written already")]
    Busy,
    /// Пока просьба шла или пока писали, открыли другой проект. Файл прежнего при этом цел.
    #[error("another project was opened meanwhile")]
    Replaced,
    /// На месте файла чужая работа, или писать в него сейчас не нам.
    #[error("{}", told(*.0))]
    NotOurs(FileTrouble),
    #[error("the file cannot be written: {0:?}")]
    File(WriteError),
    #[error("the counter of numbers cannot be written: {0:?}")]
    Counter(CounterError),
}

const fn told(trouble: FileTrouble) -> &'static str {
    match trouble {
        FileTrouble::ChangedOutside { .. } => "the file was changed by another program",
        FileTrouble::OpenElsewhere => "the project is open in another window",
        FileTrouble::LockUnreadable => {
            "the lock beside the file belongs to another user and cannot be read"
        }
    }
}

impl From<NotBegun> for NotWritten {
    fn from(why: NotBegun) -> Self {
        match why {
            NotBegun::NoFile => Self::NoFile,
            NotBegun::Busy => Self::Busy,
            NotBegun::Replaced => Self::Replaced,
        }
    }
}

impl From<StoreError> for NotWritten {
    fn from(why: StoreError) -> Self {
        let why = match why {
            StoreError::Superseded => return Self::Replaced,
            StoreError::NotStored(why) => why,
        };
        match (why.trouble(), why) {
            (Some(trouble), _) => Self::NotOurs(trouble),
            (None, NotStored::File(error)) => Self::File(error),
            (None, NotStored::Counter(error)) => Self::Counter(error),
            (None, NotStored::OpenElsewhere) => Self::NotOurs(FileTrouble::OpenElsewhere),
            (None, NotStored::LockUnreadable) => Self::NotOurs(FileTrouble::LockUnreadable),
        }
    }
}

/// Пишет проект `about` прямо сейчас, в этом же потоке: подтверждённое, без чьих-либо жестов.
pub fn write(
    host: &Host,
    home: &ProjectHome,
    to: Destination,
    about: ProjectTurn,
    cause: Cause,
) -> Result<(), NotWritten> {
    let saving = home.begin_save(host, to, about, None, cause)?;
    Ok(saving.carry_out(host, home.writer())?)
}
