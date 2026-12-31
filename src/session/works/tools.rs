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
use kernel::ProjectTurn;
use media_engine::error::EngineError;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

/// Читает, что лежит в файле, пока ответа ждут. Зовут в потоке работ: файл бывает и на медленном диске. Шаги спрашивают на каждом куске: так чтение и
/// бросают, и отличают от зависшего.
pub type Examine =
    Arc<dyn Fn(&MediaPath, Steps) -> Result<Examined, EngineError> + Send + Sync + 'static>;

/// Каким файл застали, когда за него взялись.
#[derive(Clone, Debug)]
pub struct FileLook {
    path: PathBuf,
    /// `None` — такого файла нет.
    stamp: Option<FileStamp>,
}

impl FileLook {
    fn at(path: PathBuf) -> Self {
        Self {
            stamp: FileStamp::at(&path),
            path,
        }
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
