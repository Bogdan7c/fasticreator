//! Готовые куски копий на диске. Кусок — папка с роликом и описанием: какой кадр исходника когда
//! начинается и как его понимать.
#[cfg(test)]
use super::PART;
use super::{ProxyPart, ProxyScale, file_mark};
use crate::{
    error::{EngineError, Result},
    films::film_moment,
    fingerprint::Fingerprint,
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

/// Растёт, когда тот же файл должен дать другую копию.
const VERSION: u32 = 2;
pub(super) const FILM: &str = "film";
const ABOUT: &str = "about";

/// Описание куска.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct About {
    pub(super) original: OriginalFrame,
    /// Начало каждого кадра исходника, в тиках. Первый начинается не позже куска.
    pub(super) starts: Vec<i64>,
    /// Где кончается последний. `None` — вместе с файлом.
    pub(super) end: Option<i64>,
}

#[derive(Debug)]
struct Film {
    path: Arc<Path>,
    about: About,
}

/// Кадр копии на месте кадра исходника.
#[derive(Clone, Debug)]
pub(crate) struct ProxyFrame {
    pub(crate) film: Arc<Path>,
    /// Соседние куски читают разные читатели: следующий открывается, пока прежний ещё показан.
    pub(crate) part: u32,
    /// Момент ролика.
    pub(crate) moment: MediaTime,
    pub(crate) original: OriginalFrame,
    /// Когда кадр виден в исходнике.
    pub(crate) from: MediaTime,
    pub(crate) until: Option<MediaTime>,
}

#[derive(Default)]
struct Known {
    /// Отпечатки файлов: узнавать их на каждом кадре дорого.
    files: HashMap<PathBuf, Option<u64>>,
    /// Прочитанные куски. `None` — такого на диске нет.
    films: HashMap<ProxyPart, Option<Arc<Film>>>,
    edition: u64,
}

/// Полка копий одного размера. Копия значения дешёвая и указывает на ту же полку.
#[derive(Clone)]
pub struct ProxyShelf {
    folder: Arc<Path>,
    scale: ProxyScale,
    /// Файлы, которые показывают только по оригиналу, даже если копия есть.
    forbidden: Arc<[PathBuf]>,
    known: Arc<Mutex<Known>>,
}

impl PartialEq for ProxyShelf {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.known, &other.known)
            && self.scale == other.scale
            && self.forbidden == other.forbidden
    }
}

impl std::fmt::Debug for ProxyShelf {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "ProxyShelf({})", self.folder.display())
    }
}

impl ProxyShelf {
    pub fn open(folder: PathBuf, scale: ProxyScale) -> Self {
        Self {
            folder: folder.into(),
            scale,
            forbidden: Arc::default(),
            known: Arc::default(),
        }
    }

    /// Та же полка, но копии другого размера.
    #[must_use]
    pub fn at_scale(&self, scale: ProxyScale) -> Self {
        Self {
            scale,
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

    pub const fn scale(&self) -> ProxyScale {
        self.scale
    }

    fn known(&self) -> MutexGuard<'_, Known> {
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
    pub fn arrived(&self, part: &ProxyPart) {
        let mut known = self.known();
        known.films.remove(part);
        known.edition += 1;
    }

    /// Номер последней перемены.
    pub fn edition(&self) -> u64 {
        self.known().edition
    }

    pub fn has(&self, part: &ProxyPart) -> bool {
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
    pub(crate) fn frame(&self, source: &Path, at: MediaTime) -> Option<ProxyFrame> {
        if self.forbidden.iter().any(|file| file == source) {
            return None;
        }
        let number = ProxyPart::number_at(at);
        let film = self.film(&ProxyPart {
            source: source.to_owned(),
            scale: self.scale,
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
        } = &film.about;
        let next = starts.get(place + 1).copied().or(*end);
        Some(ProxyFrame {
            film: film.path.clone(),
            part: number,
            moment: film_moment(place),
            original: *original,
            from: MediaTime::from_ticks(*starts.get(place)?),
            until: next.map(MediaTime::from_ticks),
        })
    }

    fn film(&self, part: &ProxyPart) -> Option<Arc<Film>> {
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
    pub(super) fn folder_of(&self, part: &ProxyPart) -> Option<PathBuf> {
        let known = self.known().files.get(&part.source).copied();
        let file = known.unwrap_or_else(|| {
            let print = file_mark(&part.source);
            self.known().files.insert(part.source.clone(), print);
            print
        })?;
        let mut name = Fingerprint::default();
        name.add(&file.to_le_bytes());
        name.add(&VERSION.to_le_bytes());
        name.add(&part.scale.divisor.to_le_bytes());
        name.add(&part.scale.least_side.to_le_bytes());
        name.add(&part.number.to_le_bytes());
        Some(self.folder.join(name.name()))
    }

    /// Кладёт дописанный кусок на место.
    pub(super) fn put(&self, part: &ProxyPart, about: &About, unfinished: &Path) -> Result<()> {
        let Some(target) = self.folder_of(part) else {
            return Err(EngineError::SourceMissing(part.source.clone()));
        };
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

/// Длина куска, чтобы описания в проверках не повторяли число.
#[cfg(test)]
pub(super) const fn part_length() -> MediaTime {
    PART
}
