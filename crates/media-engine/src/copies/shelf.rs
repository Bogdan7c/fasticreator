//! Готовые куски копий на диске. Кусок — папка с роликом и описанием: какой кадр исходника когда
//! начинается и как его понимать.
use super::{CopyLook, CopyPart};
use crate::{
    error::{EngineError, Result},
    films::{FilmMatrix, film_moment},
    fingerprint::{Fingerprint, SeenFile},
    render::OriginalFrame,
    time::MediaTime,
    used_mark::mark_as_used,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

pub(crate) const FILM: &str = "film";
const ABOUT: &str = "about";

/// Описание куска.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct About {
    pub(crate) original: OriginalFrame,
    /// Начало каждого кадра исходника, в тиках. Первый начинается не позже куска.
    pub(crate) starts: Vec<i64>,
    /// Где кончается последний. `None` — вместе с файлом.
    pub(crate) end: Option<i64>,
    /// Как лёг цвет ролика. В старых описаниях об этом не сказано: там всегда BT.709.
    #[serde(default)]
    pub(crate) matrix: FilmMatrix,
}

#[derive(Debug)]
struct Film {
    path: Arc<Path>,
    about: About,
}

/// Кадр копии на месте кадра исходника.
#[derive(Clone, Debug)]
pub(crate) struct CopyFrame {
    pub(crate) film: Arc<Path>,
    /// Соседние куски читают разные читатели: следующий открывается, пока прежний ещё показан.
    pub(crate) part: u32,
    /// Момент ролика.
    pub(crate) moment: MediaTime,
    pub(crate) original: OriginalFrame,
    pub(crate) matrix: FilmMatrix,
    /// Когда кадр виден в исходнике.
    pub(crate) from: MediaTime,
    pub(crate) until: Option<MediaTime>,
}

struct Known<L> {
    /// Отпечатки файлов: узнавать их на каждом кадре дорого.
    files: HashMap<PathBuf, Option<SeenFile>>,
    /// Прочитанные куски. `None` — такого на диске нет.
    films: HashMap<CopyPart<L>, Option<Arc<Film>>>,
    edition: u64,
}

impl<L> Default for Known<L> {
    fn default() -> Self {
        Self {
            files: HashMap::new(),
            films: HashMap::new(),
            edition: 0,
        }
    }
}

/// Полка копий, сделанных одинаково. Копия значения дешёвая и указывает на ту же полку.
#[derive(Clone)]
pub struct CopyShelf<L> {
    folder: Arc<Path>,
    look: L,
    /// Файлы, которые показывают только по оригиналу, даже если копия есть.
    forbidden: Arc<[PathBuf]>,
    known: Arc<Mutex<Known<L>>>,
}

impl<L: PartialEq> PartialEq for CopyShelf<L> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.known, &other.known)
            && self.look == other.look
            && self.forbidden == other.forbidden
    }
}

impl<L: std::fmt::Debug> std::fmt::Debug for CopyShelf<L> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "CopyShelf({}, {:?})",
            self.folder.display(),
            self.look
        )
    }
}

impl<L: CopyLook> CopyShelf<L> {
    pub fn open(folder: PathBuf, look: L) -> Self {
        Self {
            folder: folder.into(),
            look,
            forbidden: Arc::default(),
            known: Arc::default(),
        }
    }

    /// Та же полка, но копии, сделанные иначе.
    #[must_use]
    pub fn with_look(&self, look: L) -> Self {
        Self {
            look,
            ..self.clone()
        }
    }

    /// Та же полка, но кадров этих файлов она не отдаёт.
    #[must_use]
    pub fn without(&self, files: &[PathBuf]) -> Self {
        Self {
            forbidden: files.into(),
            ..self.clone()
        }
    }

    pub const fn look(&self) -> L {
        self.look
    }

    fn known(&self) -> MutexGuard<'_, Known<L>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Кеш чистили или файлы могли смениться: всё узнаётся заново.
    pub fn look_again(&self) {
        let mut known = self.known();
        known.files.clear();
        known.films.clear();
        known.edition += 1;
    }

    /// Кусок лёг на диск: его записал другой процесс.
    pub fn arrived(&self, part: &CopyPart<L>) {
        let mut known = self.known();
        known.films.remove(part);
        known.edition += 1;
    }

    /// Номер последней перемены.
    pub fn edition(&self) -> u64 {
        self.known().edition
    }

    pub fn has(&self, part: &CopyPart<L>) -> bool {
        self.film(part).is_some()
    }

    /// Ролик не прочитался. Кадры берутся из исходника, а кусок сделают заново.
    pub(crate) fn lost(&self, film: &Path) {
        let Some(folder) = film.parent() else { return };
        if let Err(error) = fs::remove_dir_all(folder) {
            eprintln!("Негодная копия не убрана: {error}");
        }
        self.look_again();
    }

    /// Кадр копии, который виден в момент `at` исходника. `None` — куска ещё нет.
    pub(crate) fn frame(&self, source: &Path, at: MediaTime) -> Option<CopyFrame> {
        if self.forbidden.iter().any(|file| file == source) {
            return None;
        }
        let number = CopyPart::<L>::number_at(at);
        let film = self.film(&CopyPart {
            source: source.to_owned(),
            look: self.look,
            number,
        })?;
        let begun = film
            .about
            .starts
            .partition_point(|start| *start <= at.ticks());
        // Кадр, который виден в начале куска, лежит в нём самом. Раньше первого — только в начале
        // файла, если картинка появляется не сразу.
        let place = begun.saturating_sub(1);
        let About {
            original,
            starts,
            end,
            matrix,
        } = &film.about;
        let next = starts.get(place + 1).copied().or(*end);
        Some(CopyFrame {
            film: film.path.clone(),
            part: number,
            moment: film_moment(place),
            original: *original,
            matrix: *matrix,
            from: MediaTime::from_ticks(*starts.get(place)?),
            until: next.map(MediaTime::from_ticks),
        })
    }

    fn film(&self, part: &CopyPart<L>) -> Option<Arc<Film>> {
        if let Some(known) = self.known().films.get(part) {
            return known.clone();
        }
        // Диск читается без замка: проигрыватель и окно друг друга не держат.
        let film = self.folder_of(part).and_then(|folder| read(&folder));
        let film = film.map(Arc::new);
        self.known().films.insert(part.clone(), film.clone());
        film
    }

    /// `None` — исходника нет на месте.
    pub(crate) fn folder_of(&self, part: &CopyPart<L>) -> Option<PathBuf> {
        Some(self.folder_by(&self.seen(&part.source)?, part))
    }

    /// Файл, каким его увидели впервые. `None` — его нет на месте.
    fn seen(&self, source: &Path) -> Option<SeenFile> {
        let known = self.known().files.get(source).cloned();
        known.unwrap_or_else(|| {
            let file = SeenFile::of(source).ok();
            self.known().files.insert(source.to_owned(), file.clone());
            file
        })
    }

    fn folder_by(&self, file: &SeenFile, part: &CopyPart<L>) -> PathBuf {
        let mut name = Fingerprint::default();
        name.add(&file.number().to_le_bytes());
        name.add(&L::VERSION.to_le_bytes());
        for number in part.look.numbers() {
            name.add(&number.to_le_bytes());
        }
        name.add(&part.number.to_le_bytes());
        self.folder.join(name.name())
    }

    /// Кладёт кусок без ролика: для проверок окна, где видеокарта не работает.
    #[cfg(any(test, feature = "test-support"))]
    pub fn keep_unmade(&self, part: &CopyPart<L>) -> Result<()> {
        let about = About {
            original: OriginalFrame::plain(),
            starts: vec![part.span().start.ticks()],
            end: None,
            matrix: FilmMatrix::default(),
        };
        let target = self.folder_of(part);
        let target = target.ok_or_else(|| EngineError::SourceMissing(part.source.clone()))?;
        let failure = |error: std::io::Error| EngineError::Output {
            path: target.clone(),
            reason: error.to_string(),
        };
        let unfinished = target.with_extension("part");
        fs::create_dir_all(&unfinished).map_err(failure)?;
        fs::write(unfinished.join(FILM), []).map_err(failure)?;
        self.put(part, &about, &unfinished)
    }

    /// Кладёт дописанный кусок на место. Куда ему лечь, узнавали до чтения: заменили файл с тех пор — отказ.
    pub(crate) fn put(&self, part: &CopyPart<L>, about: &About, unfinished: &Path) -> Result<()> {
        let Some(file) = self.seen(&part.source) else {
            return Err(EngineError::SourceMissing(part.source.clone()));
        };
        file.check()?;
        let target = self.folder_by(&file, part);
        let failure = |error: std::io::Error| EngineError::Output {
            path: target.clone(),
            reason: error.to_string(),
        };
        let text = serde_json::to_vec(about).map_err(|error| failure(error.into()))?;
        fs::write(unfinished.join(ABOUT), text).map_err(failure)?;
        fs::rename(unfinished, &target).map_err(failure)?;
        self.arrived(part);
        Ok(())
    }
}

fn read(folder: &Path) -> Option<Film> {
    let about = folder.join(ABOUT);
    let known = serde_json::from_slice(&fs::read(&about).ok()?).ok()?;
    let film = folder.join(FILM);
    film.is_file().then(|| {
        mark_as_used(&about);
        Film {
            path: film.into(),
            about: known,
        }
    })
}
