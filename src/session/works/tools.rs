//! Чем службы работают. У окна и у программы без окна инструменты свои, а сами службы одни и те же.
use super::{
    attention::Attention, draft_book::DraftBook, known_models::ModelShelf, underway::Steps,
};
use crate::{
    engine::{automation::Hearing, ports::Workshop, provider::examine_until},
    media::{MediaPath, SourceReport},
    model::time::Time,
};
use document::file_stamp::FileStamp;
use kernel::{ProjectTurn, Waker};
use media_engine::error::EngineError;
use std::{
    collections::HashMap,
    fs::File,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Читает, что лежит в файле, пока ответа ждут. Зовут в потоке работ: файл бывает и на медленном диске. Шаги спрашивают на каждом куске: так чтение и
/// бросают, и отличают от зависшего.
pub type Examine =
    Arc<dyn Fn(&MediaPath, Steps) -> Result<Examined, EngineError> + Send + Sync + 'static>;

/// Каким файл застали, когда за него взялись.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLook {
    path: PathBuf,
    /// `None` — такого файла нет.
    stamp: Option<FileStamp>,
}

impl FileLook {
    pub(super) fn at(path: PathBuf) -> Self {
        Self {
            stamp: FileStamp::at(&path),
            path,
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Каким открытый файл лежит здесь: даже если его имя тем временем занял другой.
    pub(super) fn of(path: PathBuf, file: &File) -> Self {
        let stamp = file.metadata().ok().as_ref().map(FileStamp::of);
        Self { path, stamp }
    }

    pub(super) const fn is_there(&self) -> bool {
        self.stamp.is_some()
    }

    /// Тот ли это ещё файл. Смотрит на диск, поэтому зовут из потока работ.
    pub fn is_same(&self) -> bool {
        FileStamp::at(&self.path) == self.stamp
    }
}

/// Прочитанное о файле и сам он, каким его читали.
#[derive(Clone, Debug)]
pub struct Examined {
    pub report: SourceReport,
    pub look: FileLook,
}

impl Examined {
    /// Приметы снимают до чтения: файл, который подменили посреди него, уже не тот.
    pub fn reading(
        path: &MediaPath,
        read: impl FnOnce() -> Result<SourceReport, EngineError>,
    ) -> Result<Self, EngineError> {
        let look = FileLook::at(path.as_str().into());
        let report = read()?;
        Ok(Self { report, look })
    }
}

/// Чтение настоящих файлов. `still_duration` — сколько в монтаже длится неподвижная картинка.
pub fn examine_files(still_duration: Time) -> Examine {
    Arc::new(move |path, steps| {
        Examined::reading(path, || {
            examine_until(path, still_duration, move || steps.should_stop())
        })
    })
}

#[derive(Clone)]
pub struct Tools {
    /// Видеокарта, очередь нейросетей и полки готового. Как считать, спрашивают у настроек в миг просьбы.
    pub workshop: Arc<dyn Workshop>,
    /// Каталог моделей и то, что из него скачано.
    pub models: ModelShelf,
    pub examine: Examine,
    pub heard: Heard,
    /// Можно ли сейчас занимать видеокарту и видеоблок.
    pub attention: Attention,
    /// Черновики файлов, которые службы пишут.
    pub drafts: DraftBook,
    /// Настройки человека. Просьба называет числа сама, а отсюда берут то, чего она не назвала, и всё для работ, о которых никто не просил.
    pub settings: Choices,
    /// Велит службам взяться за дело заново.
    pub afresh: Afresh,
}

/// Настройки, по которым службы работают. Файл настроек стоит выше служб: он о них знает, а они о нём нет. Поэтому набор здесь свой, а заполняет его хозяин
/// настроек, `WorkspaceSettings::of_works`. Понадобилось службе новое — новое поле здесь и строка там.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    /// Сколько рука должна быть спокойна, прежде чем готовить впрок.
    pub calm: Duration,
}

/// Читает их, какими они стали к этому мигу. У окна и у службы без окна они одни и те же.
#[derive(Clone)]
pub struct Choices(Arc<dyn Fn() -> Chosen + Send + Sync>);

impl Choices {
    pub fn of(read: impl Fn() -> Chosen + Send + Sync + 'static) -> Self {
        Self(Arc::new(read))
    }

    /// Там, где ни одна служба не работает.
    pub fn idle() -> Self {
        Self::of(|| Chosen {
            calm: Duration::ZERO,
        })
    }

    pub fn now(&self) -> Chosen {
        (self.0)()
    }
}

/// Служба помнит, за что бралась сама и чем это кончилось. Здесь ей говорят забыть: кеш очистили, и готового больше нет, или человек просит попробовать снова.
#[derive(Clone, Default)]
pub struct Afresh(Arc<Mutex<Told>>);

#[derive(Default)]
struct Told {
    all: u64,
    each: HashMap<String, u64>,
    waker: Option<Waker>,
}

impl Afresh {
    fn told(&self) -> MutexGuard<'_, Told> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Всем службам: готовое пропало с диска.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "первой понадобится службе, которая готовит впрок")
    )]
    pub fn all(&self) {
        let mut told = self.told();
        told.all += 1;
        told.waker.iter().for_each(Waker::wake);
    }

    /// Одной, по имени её действия.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "первой понадобится службе, которая готовит впрок")
    )]
    pub fn service(&self, action: &str) {
        let mut told = self.told();
        *told.each.entry(action.to_owned()).or_default() += 1;
        told.waker.iter().for_each(Waker::wake);
    }

    /// Сколько раз это говорили такой службе.
    pub(super) fn told_to(&self, action: &str) -> u64 {
        let told = self.told();
        told.all + told.each.get(action).copied().unwrap_or(0)
    }

    pub(super) fn wakes(&self, waker: Waker) {
        self.told().waker = Some(waker);
    }
}

/// Что программа уже услышала в файлах открытого проекта: слушать их второй раз долго. Делятся этим окно, которое слушает ради формы волны, и
/// работы со звуком.
#[derive(Clone, Default)]
pub struct Heard(Arc<Mutex<(ProjectTurn, Hearing)>>);

impl Heard {
    /// Известное об этом проекте. В другом номера файлов свои, и прежнее к ним не относится.
    pub fn in_project(&self, project: ProjectTurn) -> Hearing {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (about, hearing) = &*known;
        if *about == project {
            hearing.clone()
        } else {
            Hearing::default()
        }
    }

    pub fn learn(&self, project: ProjectTurn, hearing: &Hearing) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if known.0 != project {
            *known = (project, Hearing::default());
        }
        known.1.join(hearing);
    }
}
