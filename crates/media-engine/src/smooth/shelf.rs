//! Готовые кадры на диске. У каждого файла своя папка, в ней куски: ролик и описание, какой кадр монтажа чему
//! отвечает. Кусок появляется только целиком.
use super::{SAME_MOMENT, SmoothLook, SmoothNeed, SmoothPart, Wanted};
use crate::{
    copies::away_from,
    error::{EngineError, Result},
    films::{FilmMatrix, film_moment},
    fingerprint::{Fingerprint, SeenFile},
    render::OriginalFrame,
    time::MediaTime,
    timeline::RetouchMark,
    used_mark::mark_as_used,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Растёт, когда тот же файл должен дать другие кадры.
const VERSION: u32 = 2;
pub(super) const FILM: &str = "film";
const ABOUT: &str = "about";
/// Столько картинок рисует один помощник: смазанный кадр складывается из нескольких и стоит во столько же раз
/// дороже. Не настройка: меньше — чаще запускать процесс, больше — дольше ждать первый готовый кусок и больше
/// терять, если его прервали.
const PART_PICTURES: usize = 90;
// Самый дорогой кадр обязан помещаться, иначе он не был бы нарисован никогда.
const _: () = assert!(PART_PICTURES >= super::MOST_SAMPLES as usize);

/// Чем занят кадр монтажа.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Filled {
    /// Рисовать нечего: годится кадр файла, который начинается в этот момент.
    Real(i64),
    /// Кадр ролика с таким номером.
    Drawn(u32),
}

/// Описание куска.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct About {
    pub(super) original: OriginalFrame,
    pub(super) frames: Vec<(Wanted, Filled)>,
    /// Как лёг цвет ролика. В старых описаниях об этом не сказано: там всегда BT.709.
    #[serde(default)]
    pub(super) matrix: FilmMatrix,
}

/// Кадр, который стоит на месте недостающего.
#[derive(Clone, Debug)]
pub(crate) enum Shown {
    Real(MediaTime),
    Drawn(DrawnFrame),
}

#[derive(Clone, Debug)]
pub(crate) struct DrawnFrame {
    pub(crate) film: Arc<Path>,
    /// Соседние куски читают разные читатели: следующий открывается, пока прежний ещё показан.
    pub(crate) part: u32,
    /// Момент ролика.
    pub(crate) moment: MediaTime,
    pub(crate) original: OriginalFrame,
    pub(crate) matrix: FilmMatrix,
}

struct Film {
    path: Arc<Path>,
    original: OriginalFrame,
    matrix: FilmMatrix,
}

/// Всё, что готово для одного файла.
#[derive(Default)]
struct Ready {
    films: Vec<Film>,
    /// По моменту файла. В один момент бывают кадры с разной выдержкой.
    frames: BTreeMap<i64, Vec<(Wanted, usize, Filled)>>,
}

impl Ready {
    fn around(&self, at: i64, reach: i64) -> impl Iterator<Item = &(Wanted, usize, Filled)> {
        let near = self.frames.range(at - reach..=at + reach);
        near.flat_map(|(_, frames)| frames)
    }

    fn exact(&self, wanted: Wanted) -> Option<&(Wanted, usize, Filled)> {
        let mut near = self.around(wanted.at, SAME_MOMENT);
        near.find(|(known, ..)| known.is_same(wanted))
    }

    /// Точно этот кадр или ближайший к нему: плейхед бывает и посреди кадра монтажа.
    fn nearest(&self, wanted: Wanted) -> Option<&(Wanted, usize, Filled)> {
        self.exact(wanted).or_else(|| {
            let reach = wanted.step.abs() / 2;
            self.around(wanted.at, reach)
                .filter(|(known, ..)| known.is_smeared() == wanted.is_smeared())
                .min_by_key(|(known, ..)| (known.at - wanted.at).abs())
        })
    }
}

/// По чему рисовали: файл и его ретушь.
type Base = (PathBuf, RetouchMark);

#[derive(Default)]
struct Known {
    /// Папки файлов: узнавать отпечаток на каждом кадре дорого. `None` — файла нет на месте.
    folders: HashMap<Base, Option<(SeenFile, PathBuf)>>,
    ready: HashMap<Base, Arc<Ready>>,
    edition: u64,
}

/// Полка с готовыми кадрами. Копия значения дешёвая и указывает на ту же полку.
#[derive(Clone)]
pub struct SmoothShelf {
    folder: Arc<Path>,
    look: SmoothLook,
    /// Какую долю кадра открыт затвор: от этого зависит длина смаза.
    shutter: f32,
    known: Arc<Mutex<Known>>,
}

impl PartialEq for SmoothShelf {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.known, &other.known)
            && self.look == other.look
            && self.shutter == other.shutter
    }
}

impl std::fmt::Debug for SmoothShelf {
    /// Без пути и готового: этим текстом пользуются отпечатки кадров.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "SmoothShelf({:?}, {})", self.look, self.shutter)
    }
}

impl SmoothShelf {
    /// `shutter` — какую долю кадра открыт затвор, от нуля до единицы.
    pub fn open(folder: PathBuf, look: SmoothLook, shutter: f32) -> Self {
        let shutter = if shutter.is_finite() { shutter } else { 0.0 };
        Self {
            folder: folder.into(),
            look: look.limited(),
            shutter: shutter.clamp(0.0, 1.0),
            known: Arc::default(),
        }
    }

    /// Полка в той же папке, но с кадрами, нарисованными иначе.
    #[must_use]
    pub fn seen_by(&self, look: SmoothLook, shutter: f32) -> Self {
        Self::open(self.folder.to_path_buf(), look, shutter)
    }

    pub const fn look(&self) -> SmoothLook {
        self.look
    }

    pub const fn shutter(&self) -> f32 {
        self.shutter
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Кеш чистили или файлы могли смениться: всё узнаётся заново.
    pub fn look_again(&self) {
        let mut known = self.known();
        known.folders.clear();
        known.ready.clear();
        known.edition += 1;
    }

    /// Кусок лёг на диск: его записал другой процесс.
    pub fn arrived(&self, part: &SmoothPart) {
        let mut known = self.known();
        known.ready.remove(&(part.source.clone(), part.retouch));
        known.edition += 1;
    }

    /// Номер последней перемены.
    pub fn edition(&self) -> u64 {
        self.known().edition
    }

    /// Что показать на месте кадра `wanted`. `None` — ещё не готово.
    pub(crate) fn frame(
        &self,
        source: &Path,
        retouch: RetouchMark,
        wanted: Wanted,
    ) -> Option<Shown> {
        let ready = self.ready(source, retouch);
        let (_, film, filled) = ready.nearest(wanted)?;
        Some(match filled {
            Filled::Real(from) => Shown::Real(MediaTime::from_ticks(*from)),
            Filled::Drawn(place) => {
                let Film {
                    path,
                    original,
                    matrix,
                } = ready.films.get(*film)?;
                Shown::Drawn(DrawnFrame {
                    film: path.clone(),
                    part: *film as u32,
                    moment: film_moment(*place as usize),
                    original: *original,
                    matrix: *matrix,
                })
            }
        })
    }

    /// Готов ли точно этот кадр.
    pub(crate) fn has(&self, source: &Path, retouch: RetouchMark, wanted: Wanted) -> bool {
        self.ready(source, retouch).exact(wanted).is_some()
    }

    /// Готов ли весь этот кусок.
    pub fn has_part(&self, part: &SmoothPart) -> bool {
        let ready = self.ready(&part.source, part.retouch);
        part.frames
            .iter()
            .all(|wanted| ready.exact(*wanted).is_some())
    }

    /// Какая доля кадров клипа готова.
    pub fn share(&self, need: &SmoothNeed) -> f32 {
        let ready = self.ready(&need.source, need.retouch);
        let done = need.frames.iter();
        let done = done.filter(|wanted| ready.exact(**wanted).is_some());
        done.count() as f32 / need.frames.len().max(1) as f32
    }

    /// Следующий кусок работы: первые недостающие кадры того клипа, который ближе к `position`. `None` — всё
    /// готово. `can_draw` — можно ли рисовать этому клипу сейчас: с файлом бывает не выйдет, а отретушированный
    /// материал ещё не готов.
    pub fn lacking(
        &self,
        needs: &[SmoothNeed],
        position: MediaTime,
        can_draw: impl Fn(&SmoothNeed) -> bool,
    ) -> Option<SmoothPart> {
        let mut order: Vec<&SmoothNeed> = needs.iter().collect();
        order.sort_by_key(|need| away_from(position, need.shown));
        order.into_iter().find_map(|need| {
            if !can_draw(need) || self.folder_of(&need.source, need.retouch).is_none() {
                return None;
            }
            let ready = self.ready(&need.source, need.retouch);
            let missing = need.frames.iter().copied();
            let missing = missing.filter(|wanted| ready.exact(*wanted).is_none());
            let mut frames: Vec<Wanted> = missing.take(PART_PICTURES).collect();
            frames.truncate(self.affordable(&frames));
            // Файл читают вперёд, даже если клип идёт назад.
            frames.sort_by_key(|wanted| wanted.at);
            (!frames.is_empty()).then(|| SmoothPart {
                source: need.source.clone(),
                retouch: need.retouch,
                look: self.look,
                frames,
            })
        })
    }

    /// Сколько первых кадров по силам одному помощнику.
    fn affordable(&self, frames: &[Wanted]) -> usize {
        let mut spent = 0;
        let costs = frames.iter().map(|wanted| wanted.pictures(self.look));
        let within = costs.take_while(|cost| {
            spent += cost;
            spent <= PART_PICTURES
        });
        within.count()
    }

    /// Ролик не прочитался. На месте его кадров видно смешение соседних, а кусок сделают заново.
    pub(crate) fn lost(&self, film: &Path) {
        let Some(folder) = film.parent() else { return };
        if let Err(error) = fs::remove_dir_all(folder) {
            eprintln!("Негодные плавные кадры не убраны: {error}");
        }
        self.look_again();
    }

    fn ready(&self, source: &Path, retouch: RetouchMark) -> Arc<Ready> {
        let base = (source.to_owned(), retouch);
        if let Some(known) = self.known().ready.get(&base) {
            return known.clone();
        }
        // Диск читается без замка: проигрыватель и окно друг друга не держат.
        let ready = self
            .folder_of(source, retouch)
            .map(|folder| read_all(&folder));
        let ready = Arc::new(ready.unwrap_or_default());
        self.known().ready.insert(base, ready.clone());
        ready
    }

    /// Папка кадров одного файла. `None` — файла нет на месте.
    fn folder_of(&self, source: &Path, retouch: RetouchMark) -> Option<PathBuf> {
        let (_, folder) = self.seen(source, retouch)?;
        Some(folder)
    }

    /// Файл, каким его увидели впервые, и папка его кадров. `None` — его нет на месте.
    fn seen(&self, source: &Path, retouch: RetouchMark) -> Option<(SeenFile, PathBuf)> {
        let base = (source.to_owned(), retouch);
        let known = self.known().folders.get(&base).cloned();
        known.unwrap_or_else(|| {
            let folder = SeenFile::of(source).ok().map(|file| {
                let mut name = file.print();
                name.add(&VERSION.to_le_bytes());
                // Числа, от которых зависит картинка.
                name.add(format!("{:?}", self.look).as_bytes());
                if retouch != RetouchMark::default() {
                    name.add(format!("{retouch:?}").as_bytes());
                }
                (file, self.folder.join(name.name()))
            });
            self.known().folders.insert(base, folder.clone());
            folder
        })
    }

    /// Кладёт кусок, в котором рисовать нечего: для проверок окна, где видеокарта не работает.
    #[cfg(any(test, feature = "test-support"))]
    pub fn keep_unpainted(&self, part: &SmoothPart) -> Result<()> {
        let frames = part.frames.iter();
        let about = About {
            original: OriginalFrame::plain(),
            frames: frames
                .map(|wanted| (*wanted, Filled::Real(wanted.at)))
                .collect(),
            matrix: FilmMatrix::default(),
        };
        let target = self.home_of(part);
        let target = target.ok_or_else(|| EngineError::SourceMissing(part.source.clone()))?;
        let unfinished = target.with_extension("part");
        fs::create_dir_all(&unfinished).map_err(|error| EngineError::Output {
            path: target,
            reason: error.to_string(),
        })?;
        self.put(part, &about, &unfinished)
    }

    /// Папка, в которой окажется кусок. `None` — файла нет на месте.
    pub(super) fn home_of(&self, part: &SmoothPart) -> Option<PathBuf> {
        let mut name = Fingerprint::default();
        for Wanted { at, step, open } in &part.frames {
            for number in [at, step, open] {
                name.add(&number.to_le_bytes());
            }
        }
        Some(
            self.folder_of(&part.source, part.retouch)?
                .join(name.name()),
        )
    }

    /// Кладёт дописанный кусок на место. Куда ему лечь, узнавали до чтения: заменили файл с тех пор — отказ.
    pub(super) fn put(&self, part: &SmoothPart, about: &About, unfinished: &Path) -> Result<()> {
        let seen = self.seen(&part.source, part.retouch);
        let Some(((file, _), target)) = seen.zip(self.home_of(part)) else {
            return Err(EngineError::SourceMissing(part.source.clone()));
        };
        file.check()?;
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

/// Все куски одного файла. Недописанные и испорченные пропускаются: их сделают снова.
fn read_all(folder: &Path) -> Ready {
    let mut ready = Ready::default();
    let Ok(entries) = fs::read_dir(folder) else {
        return ready;
    };
    let mut folders: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    // Порядок папок на диске случаен, а номера читателей должны быть одинаковы от раза к разу.
    folders.sort();
    for folder in folders {
        let Some((film, frames)) = read(&folder) else {
            continue;
        };
        let number = ready.films.len();
        ready.films.push(film);
        for (wanted, filled) in frames {
            let same = ready.frames.entry(wanted.at).or_default();
            same.push((wanted, number, filled));
        }
    }
    ready
}

fn read(folder: &Path) -> Option<(Film, Vec<(Wanted, Filled)>)> {
    // Недописанный кусок лежит под именем с точкой.
    if folder.extension().is_some() {
        return None;
    }
    let about = folder.join(ABOUT);
    let known: About = serde_json::from_slice(&fs::read(&about).ok()?).ok()?;
    let film = folder.join(FILM);
    let is_drawn = |(_, filled): &(Wanted, Filled)| matches!(filled, Filled::Drawn(_));
    if known.frames.iter().any(is_drawn) && !film.is_file() {
        return None;
    }
    mark_as_used(&about);
    let film = Film {
        path: film.into(),
        original: known.original,
        matrix: known.matrix,
    };
    Some((film, known.frames))
}
