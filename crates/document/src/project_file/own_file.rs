//! Файл, в котором живёт открытый проект: где он лежит на самом деле, наш ли на нём замок и что мы в нём оставили.
//!
//! Пишет в него один. Обещают это двое, и каждый прикрывает другого: замок не пускает второе окно и службу, а сверка отпечатка
//! перед заменой — всех остальных, кто о замке не знает: текстовый редактор, облачную папку, прежнюю сборку, программу на другом
//! компьютере. Где замков не бывает, хватает и сверки: открыть и сохранить проект это не мешает.
//!
//! Читает и пишет диск тот поток, который попросил. Двое сразу один файл не пишут: очередь держит хозяин проекта.
use super::{
    CounterError, InFile, LoadError, LoadedProject, PreparedFile, ProjectWriter, SavedFile,
    WriteError,
    atomic::{DiskNumber, Over, put},
    load_document,
    locks::Locks,
    print::{FilePrint, Found},
    raise_counter,
};
use crate::disk;
use crate::{
    file_lock::{FileLock, NoLock},
    model::project::Project,
};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

/// Почему в свой файл сейчас не записать, хотя диск исправен.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileTrouble {
    /// С тех пор, как мы его прочли или записали, файл изменила другая программа. `found` — что там лежало, когда это увидели.
    ChangedOutside { found: FilePrint },
    /// Проект открыт ещё где-то: в другом окне или в службе. Писать будет он.
    OpenElsewhere,
    /// Рядом лежит замок другого пользователя, и прочесть его нам не дают. Возможно, проект открыт у него.
    LockUnreadable,
}

impl FileTrouble {
    /// Та же ли это беда. Чужая запись могла смениться ещё раз — беда всё равно прежняя.
    pub fn is_like(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

/// Что разрешили заменить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consent {
    /// Свою же прежнюю запись.
    OwnWork,
    /// Ту запись, которую видел тот, кто согласился, — и на одну эту попытку. Лежит там уже другая — спросят снова.
    Seen(FilePrint),
    /// Ничего: место должно быть свободно.
    FreePlace,
}

/// Почему файл прежний.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotStored {
    OpenElsewhere,
    LockUnreadable,
    File(WriteError),
    /// Не дописан один счёт номеров. Работа человека в файле лежит.
    Counter(CounterError),
}

impl NotStored {
    /// Чужая ли это работа на месте файла, а не беда с диском.
    pub const fn trouble(&self) -> Option<FileTrouble> {
        match self {
            Self::OpenElsewhere => Some(FileTrouble::OpenElsewhere),
            Self::LockUnreadable => Some(FileTrouble::LockUnreadable),
            Self::File(WriteError::Changed { found, .. }) => {
                Some(FileTrouble::ChangedOutside { found: *found })
            }
            Self::File(_) | Self::Counter(_) => None,
        }
    }

    /// Лежит ли на этом месте чужое, что бы это ни было.
    pub const fn is_place_taken(&self) -> bool {
        self.trouble().is_some() || matches!(self, Self::File(WriteError::PlaceTaken { .. }))
    }
}

/// Что лежит на месте файла прямо сейчас.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiesThere {
    /// То, что мы в нём оставили.
    Ours,
    /// Своего там ещё не оставляли.
    NothingYet,
    /// Чужое.
    Theirs(FilePrint),
    /// Файла нет, а папка его на месте.
    Gone,
    /// Нет и самой папки, или она теперь на другом диске: тот, где проект жил, отключили.
    PlaceIsGone,
    /// Диск не ответил.
    Unknown(ErrorKind),
}

/// Чем кончилось, когда файл хотели убрать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    Removed,
    /// Его открыли, поправили или убрали без нас: дела до него больше нет.
    NotOurs,
    /// Файл наш, а диск его не отдал. Стоит попробовать ещё раз.
    Refused(ErrorKind),
    /// Он наш и цел, но в последний миг оказалось, что он ещё нужен.
    StillNeeded,
}

#[derive(Debug)]
pub struct OwnFile {
    /// Ссылки раскрыты. Пишут сюда: замена по имени ссылки оставила бы сам файл прежним.
    real: PathBuf,
    /// Файлы, которые держит эта программа. Замок на своём она делит сама с собой, сколько бы раз его ни открыла.
    locks: Locks,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    guard: Guard,
    /// Что мы оставили в файле. `None` — ещё ничего.
    left: Option<FilePrint>,
    /// Чужое на месте нашего.
    foreign: Option<FilePrint>,
    /// Диск, на котором мы его оставили. `None` — его не узнать.
    disk: Option<DiskNumber>,
}

#[derive(Debug, Clone)]
enum Guard {
    Held(Arc<FileLock>),
    Elsewhere,
    Unreadable,
    /// Замков здесь не бывает. Писать это не мешает: остаётся сверка.
    Impossible(ErrorKind),
    /// Ещё не запирали.
    None,
}

/// Право писать проект. Пока оно на руках, замок не отпустят, даже если проект из файла уже ушёл: начатое рядом с файлом успеют кончить.
#[derive(Debug)]
pub struct WriteRight(Guard);

impl WriteRight {
    /// Удержит ли оно другое окно. Там, где замков не бывает, — нет.
    pub const fn is_exclusive(&self) -> bool {
        matches!(self.0, Guard::Held(_))
    }
}

impl OwnFile {
    /// Берёт право писать. Отказ — пишет сюда другой.
    pub fn right(&self) -> Result<WriteRight, NotStored> {
        self.hold()?;
        Ok(WriteRight(self.state().guard.clone()))
    }

    /// Открывает проект. Занятый файл тоже открывается: смотреть и править можно, а писать будет тот, кто занял его раньше.
    ///
    /// Запирают раньше, чем читают: прочитанное уже никто из своих не заменит. `locks` — файлы, которые эта программа держит сейчас: открыть
    /// такой же заново ей ничто не мешает.
    pub fn read(path: &Path, locks: &Locks) -> Result<(LoadedProject, Self), LoadError> {
        // Файла нет — запирать нечего. Почему, скажет само чтение.
        let guard = path.is_file().then(|| Guard::of(&real_place(path), locks));
        let loaded = load_document(path)?;
        let real = real_place(path);
        let own = Self {
            locks: locks.clone(),
            state: Mutex::new(State {
                guard: guard.unwrap_or(Guard::None),
                left: Some(loaded.print),
                foreign: None,
                disk: DiskNumber::under(&real),
            }),
            real,
        };
        Ok((loaded, own))
    }

    /// Место, куда проект ещё только запишут.
    pub fn at(path: &Path, locks: &Locks) -> Self {
        Self::at_real(real_place(path), locks)
    }

    /// То же, а куда ведёт имя, уже узнали. Диска не касается.
    pub fn at_real(real: PathBuf, locks: &Locks) -> Self {
        Self {
            real,
            locks: locks.clone(),
            state: Mutex::new(State {
                guard: Guard::None,
                left: None,
                foreign: None,
                disk: None,
            }),
        }
    }

    pub fn real(&self) -> &Path {
        &self.real
    }

    /// Тот ли это файл. Имя другое, а файл может быть тот же.
    pub fn is_at(&self, path: &Path) -> bool {
        real_place(path) == self.real
    }

    /// Что мешало писать в последний раз. Диска не касается.
    pub fn trouble(&self) -> Option<FileTrouble> {
        self.state().trouble()
    }

    /// Смотрит, не прошла ли беда: тот, кто держал файл, мог уйти, а чужую запись — отменить.
    pub fn look_again(&self) -> Option<FileTrouble> {
        if self.hold().is_ok() {
            let on_disk = FilePrint::on_disk(&self.real);
            let mut state = self.state();
            // Файл не прочитался — о беде с диском скажет сама запись.
            let found = on_disk.ok().flatten();
            state.foreign = found.filter(|found| Some(*found) != state.left);
        }
        self.trouble()
    }

    /// Что мы в файле прочли или записали последним. Диска не касается.
    pub fn left(&self) -> Option<FilePrint> {
        self.state().left
    }

    /// Смотрит, что лежит на месте файла. Чужое запоминает: писать сюда после этого нельзя, пока человек не решит.
    pub fn lies_there(&self) -> LiesThere {
        let (left, disk) = {
            let state = self.state();
            (state.left, state.disk)
        };
        let Some(left) = left else {
            return LiesThere::NothingYet;
        };
        match FilePrint::on_disk(&self.real) {
            Ok(Some(found)) if found == left => LiesThere::Ours,
            Ok(Some(found)) => {
                self.state().foreign = Some(found);
                LiesThere::Theirs(found)
            }
            Ok(None) if disk.is_none_or(|disk| disk.is_under(&self.real)) => LiesThere::Gone,
            Ok(None) => LiesThere::PlaceIsGone,
            Err(error) => LiesThere::Unknown(error.kind()),
        }
    }

    /// На месте ли файл и то ли в нём, что мы оставили.
    pub fn is_as_we_left(&self) -> bool {
        let left = self.left();
        left.is_some() && FilePrint::on_disk(&self.real).is_ok_and(|found| found == left)
    }

    /// Убирает файл, если в нём лежит ровно то, что мы оставили, и больше никто его не открыл. Сомневаются — оставляют.
    ///
    /// `is_spare` спрашивают последним, когда файл уже заперт и прочитан: пока его ждали, основания убирать могли и пропасть. Отвечать он вправе не сразу, поэтому после
    /// него ещё раз смотрят, тот ли это файл.
    ///
    /// Файл остался, а держали его и до того — держат и дальше: он по-прежнему тех, кто с ним сидит, и соседнему окну его не отдают.
    pub fn remove(&self, is_spare: &dyn Fn() -> bool) -> Removal {
        let was_held = self.state().guard.is_held();
        let left = self.left().filter(|_| self.hold().is_ok());
        let no_lock = match self.state().guard {
            Guard::Impossible(why) => Some(why),
            Guard::Held(_) | Guard::Elsewhere | Guard::Unreadable | Guard::None => None,
        };
        let removal = match (left, no_lock) {
            (None, _) => Removal::NotOurs,
            // Без замка не узнать, не открыт ли он у кого-нибудь.
            (Some(_), Some(why)) => Removal::Refused(why),
            (Some(left), None) => self.remove_holding(left, is_spare),
        };
        let is_still_ours = matches!(removal, Removal::StillNeeded | Removal::Refused(_));
        if !(was_held && is_still_ours) {
            self.let_go();
        }
        removal
    }

    /// Убирает пустой файл, который завели под запись, а она сорвалась. Терять в нём нечего, поэтому хватает сверки и там, где замков не
    /// бывает.
    pub fn remove_blank(&self) -> Removal {
        let removal = match self.hold() {
            Ok(()) => self.remove_holding(FilePrint::of(&[]), &|| true),
            Err(_) => Removal::NotOurs,
        };
        self.let_go();
        removal
    }

    fn remove_holding(&self, expected: FilePrint, is_spare: &dyn Fn() -> bool) -> Removal {
        if self.state().guard.is_shared() {
            return Removal::NotOurs;
        }
        let found = match Found::at(&self.real) {
            Ok(found) => found,
            Err(why) => return Removal::Refused(why.kind()),
        };
        // С этого мига и до конца уборки файл не займёт и никто из своих. Кто успел раньше — тому он и нужен.
        let _leaving = {
            let state = self.state();
            match &state.guard {
                Guard::Held(lock) => match self.locks.begin_leaving(&self.real, lock) {
                    Some(leaving) => Some(leaving),
                    None => return Removal::NotOurs,
                },
                // Пустой файл убирают и там, где замков не бывает.
                Guard::Impossible(_) | Guard::Elsewhere | Guard::Unreadable | Guard::None => None,
            }
        };
        let Some(found) = found.filter(|found| found.print == expected) else {
            return Removal::NotOurs;
        };
        if !is_spare() {
            return Removal::StillNeeded;
        }
        // Дальше не ждут ничего: между этим взглядом и уборкой остаётся одно удаление.
        if !found.is_still_at(&self.real) {
            return Removal::NotOurs;
        }
        match disk::remove_file(&self.real) {
            Ok(()) => Removal::Removed,
            Err(why) => Removal::Refused(why.kind()),
        }
    }

    /// Отпускает файл: проект из него ушёл. Запоздавшая запись запрёт его заново сама.
    pub fn let_go(&self) {
        let former = std::mem::replace(&mut self.state().guard, Guard::None);
        // Соседний файл убирают уже без своего замка.
        drop(former);
    }

    pub fn save(
        &self,
        file: &PreparedFile,
        consent: Consent,
        writer: &dyn ProjectWriter,
    ) -> Result<SystemTime, NotStored> {
        self.hold()?;
        let over = match consent {
            // В своём файле за это время могла лечь и своя запись: спрашивать о ней не о чем.
            Consent::Seen(_) if self.is_as_we_left() => self.over_our_own(),
            Consent::Seen(seen) => Over::Known(seen),
            Consent::FreePlace => Over::Nothing,
            // Своего там ещё не было — значит, и заменять нечего.
            Consent::OwnWork => self.over_our_own(),
        };
        let saved = put(file.bytes(), &self.real, over, writer);
        match &saved {
            Err(WriteError::Changed { found, .. }) => self.state().foreign = Some(*found),
            // Диск не подтвердил, что файл до него дошёл, но лежит здесь уже он: чужим его не назовут.
            Err(WriteError::NotConfirmed { now, .. }) => self.now_lies_here(*now),
            Ok(_) | Err(_) => {}
        }
        Ok(self.now_holds(&saved.map_err(NotStored::File)?))
    }

    /// Дописывает счёт номеров: он дошёл до `reached`. `document` — главная ветка, какой она лежит в файле, насколько знает редактор.
    pub fn count(
        &self,
        (document, reached): (&Project, u64),
        writer: &dyn ProjectWriter,
    ) -> Result<SystemTime, NotStored> {
        self.hold()?;
        // Своего там ещё не было — значит, и считать не за кем.
        let print = self
            .left()
            .ok_or(NotStored::Counter(CounterError::Changed))?;
        let known = (InFile { document, print }, reached);
        let saved = raise_counter(&self.real, known, writer);
        if let Err(CounterError::Unwritable(WriteError::NotConfirmed { now, .. })) = &saved {
            self.now_lies_here(*now);
        }
        Ok(self.now_holds(&saved.map_err(NotStored::Counter)?))
    }

    /// Свою же прежнюю запись и на том же диске.
    fn over_our_own(&self) -> Over {
        let state = self.state();
        state
            .left
            .map_or(Over::Nothing, |left| Over::Ours(left, state.disk))
    }

    fn now_holds(&self, saved: &SavedFile) -> SystemTime {
        self.now_lies_here(saved.print);
        saved.written_at
    }

    fn now_lies_here(&self, print: FilePrint) {
        let disk = DiskNumber::under(&self.real);
        let mut state = self.state();
        state.disk = disk;
        state.left = Some(print);
        state.foreign = None;
    }

    /// Берёт замок, если его ещё нет. Замков здесь не бывает — тоже успех: остаётся сверка.
    pub fn hold(&self) -> Result<(), NotStored> {
        let guard = self.state().guard.clone();
        if guard.is_held() {
            return Ok(());
        }
        let guard = Guard::of(&self.real, &self.locks);
        let held = match guard {
            Guard::Elsewhere => Err(NotStored::OpenElsewhere),
            Guard::Unreadable => Err(NotStored::LockUnreadable),
            Guard::Held(_) | Guard::Impossible(_) | Guard::None => Ok(()),
        };
        // Прежний замок отпускают уже без своего.
        let former = std::mem::replace(&mut self.state().guard, guard);
        drop(former);
        held
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Под этим замком лишь переставляют готовое: упавший поток оставил после себя целое.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn trouble(&self) -> Option<FileTrouble> {
        match self.guard {
            Guard::Elsewhere => Some(FileTrouble::OpenElsewhere),
            Guard::Unreadable => Some(FileTrouble::LockUnreadable),
            Guard::Held(_) | Guard::Impossible(_) | Guard::None => {
                let found = self.foreign?;
                Some(FileTrouble::ChangedOutside { found })
            }
        }
    }
}

impl Guard {
    /// Заперт ли файл нами прямо сейчас.
    fn is_held(&self) -> bool {
        matches!(self, Self::Held(lock) if lock.is_held())
    }

    /// Открыт ли этот файл в этой же программе ещё раз: замок у них тогда общий.
    fn is_shared(&self) -> bool {
        matches!(self, Self::Held(lock) if Arc::strong_count(lock) > 1)
    }

    fn of(real: &Path, locks: &Locks) -> Self {
        match locks.take(real) {
            Ok(lock) => Self::Held(lock),
            Err(NoLock::Taken) => Self::Elsewhere,
            Err(NoLock::Unreadable) => Self::Unreadable,
            Err(NoLock::Unavailable(why)) => Self::Impossible(why.kind()),
        }
    }
}

/// Куда ведёт путь на самом деле. Файла ещё нет — раскрывают его папку.
pub fn real_place(path: &Path) -> PathBuf {
    if let Ok(real) = disk::canonicalize(path) {
        return real;
    }
    let (folder, name) = (path.parent(), path.file_name());
    // У имени без папки она — нынешняя.
    let folder = folder.map(|folder| match folder.as_os_str().is_empty() {
        true => Path::new("."),
        false => folder,
    });
    let folder = folder.and_then(|folder| disk::canonicalize(folder).ok());
    match (folder, name) {
        (Some(folder), Some(name)) => folder.join(name),
        _ => path.to_owned(),
    }
}
