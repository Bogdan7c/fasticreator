//! Начатая запись проекта: снимок и место, взятые вместе. Файл пишет тот поток, которому её отдали: у окна свой, чтобы оно не
//! замирало, у чужой просьбы — тот, что её принёс.
use super::{
    home::{NotBegun, ProjectHome},
    names::{Destination, Spot},
    queue::SnapshotNumber,
};
use crate::{
    editor::{CountBegin, SaveTicket},
    engine::solids::folder_beside,
    model::window_view::WindowView,
    project_file::{
        Consent, CounterError, FileTrouble, NotStored, OwnFile, PreparedFile, ProjectRecord,
        ProjectWriter, WorkMarks, WriteError,
    },
};
use kernel::{Cause, Host, ProjectSave, ProjectTurn};
use std::{
    io,
    path::{Path, PathBuf},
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
    Project(Box<WholeSave>),
    /// Один счёт номеров: человек об этой записи не просил.
    Counter(CountBegin),
}

/// Проект целиком и всё, что ложится в файл рядом с ним.
pub(super) struct WholeSave {
    /// Все ветки, снятые разом.
    pub(super) begin: ProjectSave,
    pub(super) view: WindowView,
    /// Какая работа в снимок вошла.
    marks: WorkMarks,
    physics: PhysicsLeft,
    /// Собирают его один раз.
    ready: OnceLock<Ready>,
}

/// Где осталась физика проекта, когда он переезжал.
#[derive(Clone)]
pub(super) struct PhysicsLeft {
    /// Прежние файлы проекта, рядом с которыми она ещё лежит.
    at: Vec<PathBuf>,
    /// Файл, из которого проект этой записью уходит. Есть ли рядом с ним физика, знает только диск.
    leaves: Option<PathBuf>,
}

/// Готовый файл и то, что в нём сказано о прежних местах.
struct Ready {
    text: Result<PreparedFile, WriteError>,
    physics_left_at: Vec<PathBuf>,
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
            What::Project(own) => own.begin.ticket,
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

    /// Собирает файл в памяти. Диска не касается: кто ждёт его не дольше срока, зовёт это раньше, чем начинает ждать. Без диска не собрать — соберёт сама запись.
    pub fn prepare(&self) {
        if let What::Project(own) = &self.what
            && own.physics.is_known()
        {
            // Не собрался — об этом скажет сама запись.
            own.ready();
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
            What::Project(own) => match &own.ready().text {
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

impl WholeSave {
    pub(super) fn new(
        begin: ProjectSave,
        (view, marks): (WindowView, WorkMarks),
        physics: PhysicsLeft,
    ) -> Self {
        Self {
            begin,
            view,
            marks,
            physics,
            ready: OnceLock::new(),
        }
    }

    /// Прежние места, о которых сказано в записанном файле.
    pub(super) fn physics_left_at(&self) -> Vec<PathBuf> {
        let ready = self.ready.get();
        ready.map_or_else(
            || self.physics.at.clone(),
            |ready| ready.physics_left_at.clone(),
        )
    }

    fn ready(&self) -> &Ready {
        self.ready.get_or_init(|| {
            let physics_left_at = self.physics.ask_the_disk();
            let record = ProjectRecord::of_project(&self.begin.snapshot, self.begin.identity);
            let record = record.seen_as(self.view).marked(&self.marks);
            let record = record.with_variants(&self.begin.variants);
            Ready {
                text: PreparedFile::of(record.with_physics_left_at(&physics_left_at)),
                physics_left_at,
            }
        })
    }
}

impl PhysicsLeft {
    pub(super) const fn behind(at: Vec<PathBuf>, leaves: Option<PathBuf>) -> Self {
        Self { at, leaves }
    }

    /// Всё ли известно и без диска.
    const fn is_known(&self) -> bool {
        self.leaves.is_none()
    }

    fn ask_the_disk(&self) -> Vec<PathBuf> {
        let left = self.leaves.iter();
        let left = left.filter(|file| may_have_physics(file));
        self.at.iter().chain(left).cloned().collect()
    }
}

/// Могла ли рядом с этим файлом проекта остаться физика. Папки нет, а сам проект на месте — её там и не было. Нет и проекта, или диск не отвечает — он, скорее всего, отключён: о таком месте
/// помнят, иначе после перезапуска спросить о нём будет не у кого.
fn may_have_physics(project: &Path) -> bool {
    match std::fs::metadata(folder_beside(project)) {
        Ok(folder) => folder.is_dir(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            !project.try_exists().unwrap_or(false)
        }
        Err(_) => true,
    }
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
    // Взгляда у программы нет: в файле остаётся прежний.
    let saving = home.begin_save_in_turn(host, &to, about, None, &cause)?;
    Ok(saving.carry_out(host, home.writer())?)
}
