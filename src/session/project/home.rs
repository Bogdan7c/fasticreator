//! Файл открытого проекта: где он лежит, как на проект смотрели, когда записывали, и всё, что касается файла и документа сразу.
//!
//! Документ принадлежит сессии, а место файла — программе. Порознь их менять нельзя: взять место одного проекта и снимок
//! другого — значит записать второй поверх первого. Поэтому сменить проект, начать запись и принять её можно только отсюда, под
//! одним замком. Берут его раньше замка сессии и никогда не наоборот: ядро зовёт порты программы без своего замка.
use super::{
    file::ProjectFile,
    saving::{Saving, StoreError, What},
};
use crate::{
    editor::{AutosaveScope, SaveTarget},
    model::{project::Project, window_view::WindowView},
    project_file::{AtomicProjectWriter, FILE_EXTENSION, FORMER_FILE_EXTENSIONS, ProjectWriter},
};
use kernel::{AutosaveStart, Cause, Host, MayLose, Opened};
use protocol::Refusal;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

/// Копия стоит указателя.
#[derive(Clone)]
pub struct ProjectHome(Arc<Home>);

struct Home {
    place: Mutex<Place>,
    /// Файлы, которые пишут прямо сейчас. По одному пути пишут по очереди.
    written_now: Mutex<Vec<PathBuf>>,
    freed: Condvar,
    writer: Arc<dyn ProjectWriter + Sync>,
}

#[derive(Debug, Default)]
struct Place {
    /// `None` — у проекта ещё нет файла.
    path: Option<PathBuf>,
    /// Взгляд, записанный в файле: чужая запись его не меняет.
    view: WindowView,
    /// Который это проект по счёту.
    turn: u64,
    /// Файл, в который нынешний проект пишут, пока запись не принята.
    claimed: Option<PathBuf>,
}

/// На что меняют открытый проект.
pub enum Next {
    File(Box<ProjectFile>),
    New(Box<Project>),
}

/// Куда писать.
#[derive(Debug, Clone, Copy)]
pub enum Destination<'a> {
    /// Туда, где проект лежит сейчас. Место узнают вместе со снимком: заранее взятое могло стать чужим.
    OwnFile,
    File(&'a Path),
}

/// Почему запись не началась.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotBegun {
    /// Файла у проекта ещё нет.
    NoFile,
    /// Прежняя запись не кончилась.
    Busy,
}

impl Default for ProjectHome {
    fn default() -> Self {
        Self::written_by(Arc::new(AtomicProjectWriter::new()))
    }
}

fn whole<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // Под этими замками лишь переставляют готовое: упавший поток оставил после себя целое.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ProjectHome {
    /// `writer` пишет файл, когда его просит не окно: у окна исполнитель свой.
    pub fn written_by(writer: Arc<dyn ProjectWriter + Sync>) -> Self {
        Self(Arc::new(Home {
            place: Mutex::default(),
            written_now: Mutex::default(),
            freed: Condvar::new(),
            writer,
        }))
    }

    pub(super) fn writer(&self) -> &dyn ProjectWriter {
        &*self.0.writer
    }

    pub fn path(&self) -> Option<PathBuf> {
        whole(&self.0.place).path.clone()
    }

    /// Тот ли это файл, в котором проект лежит. Ссылки раскрываются: имя другое, а файл может быть тот же.
    pub fn is_at(&self, path: &Path) -> bool {
        self.path().is_some_and(|own| is_same_file(&own, path))
    }

    /// С какого файла сессия начнёт. Документ этого файла ей отдадут при рождении: пока её нет, разойтись им не с чем.
    pub fn begin_at(&self, (path, view): (PathBuf, WindowView)) {
        *whole(&self.0.place) = Place {
            path: Some(path),
            view,
            ..Place::default()
        };
    }

    /// Открывает другой проект. Не открылся — не изменилось ничего: ни документ, ни место.
    pub fn replace(&self, host: &Host, next: Next, may_lose: MayLose) -> Result<(), Refusal> {
        let (opened, at) = match next {
            Next::File(file) => {
                let (opened, at) = file.split();
                (opened, Some(at))
            }
            Next::New(document) => (Opened::new(*document), None),
        };
        let (path, view) = at.unzip();
        let mut place = whole(&self.0.place);
        host.open_losing(opened, may_lose)?;
        *place = Place {
            path,
            view: view.unwrap_or_default(),
            turn: place.turn + 1,
            claimed: None,
        };
        Ok(())
    }

    /// Начинает запись: снимок, место и проект, которому они принадлежат, берутся вместе. `view` — как на проект смотрят;
    /// `None` — просит не окно, и в файле остаётся прежний взгляд.
    pub fn begin_save(
        &self,
        host: &Host,
        to: Destination<'_>,
        view: Option<WindowView>,
        cause: Cause,
    ) -> Result<Saving, NotBegun> {
        loop {
            let (own, turn) = {
                let place = whole(&self.0.place);
                (place.path.clone(), place.turn)
            };
            let path = match to {
                Destination::OwnFile => own.clone().ok_or(NotBegun::NoFile)?,
                Destination::File(path) => path.to_owned(),
            };
            // Файлы сличают без замка: диск бывает и медленным. Место за это время сменилось — сличают заново.
            let target = target_of(own.as_deref(), &path);
            let mut place = whole(&self.0.place);
            if (place.turn, &place.path) != (turn, &own) {
                continue;
            }
            let begin = host.begin_save(target, cause).ok_or(NotBegun::Busy)?;
            place.claimed = Some(path.clone());
            let view = view.unwrap_or(place.view);
            return Ok(self.saving(turn, path, What::Project { begin, view }));
        }
    }

    /// То же без просьбы: работа, которой нет в файле, или один счёт номеров. `None` — писать нечего или некуда.
    pub fn begin_autosave(&self, host: &Host, scope: AutosaveScope) -> Option<Saving> {
        let mut place = whole(&self.0.place);
        let path = place.path.clone()?;
        let what = match host.begin_autosave(scope)? {
            AutosaveStart::Project(begin) => {
                place.claimed = Some(path.clone());
                let view = place.view;
                What::Project { begin, view }
            }
            AutosaveStart::Counter(begin) => What::Counter(begin),
        };
        Some(self.saving(place.turn, path, what))
    }

    fn saving(&self, turn: u64, path: PathBuf, what: What) -> Saving {
        Saving {
            home: self.clone(),
            turn,
            path,
            what,
        }
    }

    /// Принимает конец записи. `false` — проект уже другой: файл прежнего цел, а нынешнего это не касается.
    pub fn finish(
        &self,
        host: &Host,
        saving: &Saving,
        stored: &Result<SystemTime, StoreError>,
    ) -> bool {
        let mut place = whole(&self.0.place);
        let is_own = match stored {
            Ok(written_at) => host.complete_save(saving.ticket(), *written_at),
            Err(_) => host.fail_save(saving.ticket()),
        };
        if let What::Project { view, .. } = &saving.what
            && is_own
        {
            place.claimed = None;
            if stored.is_ok() {
                place.path = Some(saving.path.clone());
                place.view = *view;
            }
        }
        is_own
    }

    /// Занял ли этот файл другой проект, пока запись ждала очереди. Тогда она уже ничья и новое не затирает.
    pub(super) fn is_taken_from(&self, saving: &Saving) -> bool {
        let (turn, held) = {
            let place = whole(&self.0.place);
            (place.turn, [place.path.clone(), place.claimed.clone()])
        };
        let mut held = held.into_iter().flatten();
        turn != saving.turn && held.any(|path| is_same_file(&path, &saving.path))
    }

    /// Ждёт, пока этот файл допишут, и занимает его.
    pub(super) fn take_turn(&self, path: &Path) -> Turn<'_> {
        // Под разными именами бывает один файл. Не раскрылось — файла ещё нет, и другого имени у него тоже.
        let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let is_busy = |paths: &mut Vec<PathBuf>| paths.contains(&path);
        let waited = self.0.freed.wait_while(whole(&self.0.written_now), is_busy);
        let mut paths = waited.unwrap_or_else(PoisonError::into_inner);
        paths.push(path.clone());
        Turn {
            home: &self.0,
            path,
        }
    }
}

/// Очередь у файла. Отпустили — пишет следующий.
pub(super) struct Turn<'a> {
    home: &'a Home,
    path: PathBuf,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        whole(&self.home.written_now).retain(|busy| *busy != self.path);
        self.home.freed.notify_all();
    }
}

/// Чем станет запись по этому пути: своим файлом или копией. У ещё не записанного проекта любой файл — свой.
fn target_of(own: Option<&Path>, path: &Path) -> SaveTarget {
    match own {
        Some(own) if !is_same_file(own, path) => SaveTarget::OtherFile,
        _ => SaveTarget::OwnFile,
    }
}

fn is_same_file(own: &Path, chosen: &Path) -> bool {
    own == chosen
        || matches!((own.canonicalize(), chosen.canonicalize()), (Ok(own), Ok(chosen)) if own == chosen)
}

/// Называется ли файл как проект. Другое имя не нашёл бы диалог Open.
pub fn is_project_name(path: &Path) -> bool {
    let mut known = std::iter::once(FILE_EXTENSION).chain(FORMER_FILE_EXTENSIONS);
    let extension = path.extension();
    extension.is_some_and(|extension| known.any(|own| extension.eq_ignore_ascii_case(own)))
}
