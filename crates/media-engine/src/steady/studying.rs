//! Сама работа: посмотреть, как шла камера, и придумать по этому плавный путь. Своего потока здесь нет: зовут её те, кто может подождать.
use super::{
    Filmed, HeldFrame, Steadied, SteadyBy, SteadyNeed,
    edges::{EdgePart, Rims, edges_of},
    grid::{COLUMNS, ROWS},
    path::solve_with_edges,
    record::{Record, path_by},
    watch::{Pose, Watcher},
};
use crate::{
    error::{EngineError, Result},
    fingerprint::SeenFile,
    render::study::{StudyDirection, StudyFit, StudyReader},
    tracking::motion::Motion,
    veils::tidy,
};
use gpu::Gpu;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// Точнее искать незачем: точки находятся до сотых долей пикселя.
const LONGEST_SIDE: u32 = 1280;
/// Сколько замеров держать в памяти: ползунок двигают много раз подряд.
const REMEMBERED: usize = 8;

/// Где лежат замеры и сколько места им можно занять.
#[derive(Clone, Debug)]
pub struct SteadyShelf {
    pub folder: PathBuf,
    /// Где лежат края кадров. Их пишет [`super::make_edges`].
    pub edges: PathBuf,
    pub limit: u64,
}

#[cfg(any(test, feature = "test-support"))]
impl SteadyShelf {
    /// Где лежит или ляжет замер этого отрезка.
    pub fn record_of(&self, filmed: &Filmed) -> Result<PathBuf> {
        Ok(SeenFilmed::of(filmed)?.path(self))
    }
}

/// Готовый путь.
#[derive(Clone, Debug)]
pub struct Studied {
    pub steadied: Arc<Steadied>,
    /// Каких кусков краёв ещё нет: с ними картинку пришлось бы приближать меньше.
    pub lacks: Vec<EdgePart>,
}

/// Слышит готовую долю и отвечает, нужна ли работа ещё.
pub type SteadyWatch<'a> = dyn FnMut(f32) -> bool + 'a;

/// Считает всё, чего не хватает, и только потом возвращается: так готовят экспорт. Ответы стоят в
/// порядке просьб; `None` — не вышло, и клип показывают как снят, так же как в окне.
pub fn steady_now(
    gpu: &Gpu,
    shelf: &SteadyShelf,
    needs: &[SteadyNeed],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<Option<Arc<Steadied>>>> {
    let records = Records::default();
    let count = needs.len() as f32;
    let mut ready = Vec::with_capacity(needs.len());
    for (done, need) in needs.iter().enumerate() {
        let mut watch = |share: f32| {
            progress((done as f32 + share) / count);
            !cancel.load(Ordering::Relaxed)
        };
        match records.study(gpu, shelf, need, &mut watch) {
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Ok(answer) => ready.push(Some(answer.steadied)),
            Err(error) => {
                eprintln!("Тряска не убрана: {error}");
                ready.push(None);
            }
        }
    }
    Ok(ready)
}

/// Что известно о пути, если смотреть только на полку.
#[derive(Clone, Debug, PartialEq)]
pub enum KnownPath {
    Ready(Arc<Steadied>),
    /// Держаться не за что, и сколько ни считай, другого ответа не будет: клип показывают, как он снят.
    Hopeless,
    /// Замера нет.
    Missing,
}

/// Пути, для которых всё уже лежит на диске, и куски краёв, без которых они приближают картинку
/// сильнее. Ни одного файла с видео здесь не открывается: после этого в том же процессе можно
/// кодировать.
pub fn steady_known(shelf: &SteadyShelf, needs: &[SteadyNeed]) -> (Vec<KnownPath>, Vec<EdgePart>) {
    let mut lacking: Vec<EdgePart> = Vec::new();
    let records = Records::default();
    let known = needs.iter().map(|need| {
        let measured = match &need.by {
            SteadyBy::Camera(filmed) => {
                let seen = SeenFilmed::of(filmed).ok();
                let Some(measured) = seen.and_then(|seen| records.find(shelf, &seen)) else {
                    return KnownPath::Missing;
                };
                Some(measured)
            }
            SteadyBy::Object { .. } => None,
        };
        match solve_measured(shelf, need, measured.as_ref(), &mut || true) {
            Ok(answer) => {
                for part in answer.lacks {
                    if !lacking.contains(&part) {
                        lacking.push(part);
                    }
                }
                KnownPath::Ready(answer.steadied)
            }
            Err(EngineError::NothingToTrack) => KnownPath::Hopeless,
            Err(_) => KnownPath::Missing,
        }
    });
    let known = known.collect();
    (known, lacking)
}

/// Движение камеры на одном отрезке. Что внутри, знает только стабилизация.
#[derive(Clone, Debug)]
pub struct Measured(Arc<Record>);

/// Придумывает плавный путь. `measured` — замер, если путь ищут по кадрам: где был предмет, просьба говорит сама.
pub fn solve_measured(
    shelf: &SteadyShelf,
    need: &SteadyNeed,
    measured: Option<&Measured>,
    is_wanted: &mut dyn FnMut() -> bool,
) -> Result<Studied> {
    match (&need.by, measured) {
        (SteadyBy::Camera(_), Some(Measured(record))) => {
            answer(shelf, need, &record.poses, record.aspect, is_wanted)
        }
        (SteadyBy::Camera(_), None) => Err(EngineError::NothingToTrack),
        (SteadyBy::Object { aspect, frames }, _) => {
            answer(shelf, need, &poses_of(frames), *aspect, is_wanted)
        }
    }
}

/// Придумывает путь по известному движению камеры.
fn answer(
    shelf: &SteadyShelf,
    need: &SteadyNeed,
    poses: &[Pose],
    aspect: f64,
    is_wanted: &mut dyn FnMut() -> bool,
) -> Result<Studied> {
    // Ни одного кадра, на котором было бы за что зацепиться: выдуманный путь только раскачал бы картинку.
    if !poses.iter().any(|pose| pose.is_sure) {
        return Err(EngineError::NothingToTrack);
    }
    let edges = match &need.fill {
        Some(filmed) => edges_of(&shelf.edges, filmed, poses, is_wanted)?,
        None => Rims::Lacking(Vec::new()),
    };
    let (steadied, lacks) = match edges {
        Rims::Ready(edges) => {
            let steadied = solve_with_edges(poses, &edges, aspect, &need.wish, is_wanted)?;
            (steadied, Vec::new())
        }
        // Края закроет одно приближение.
        Rims::Lacking(lacks) => {
            let nothing = vec![None; poses.len()];
            let steadied = solve_with_edges(poses, &nothing, aspect, &need.wish, is_wanted)?;
            (steadied, lacks)
        }
    };
    if steadied.is_empty() {
        return Err(EngineError::NothingToTrack);
    }
    Ok(Studied {
        steadied: Arc::new(steadied),
        lacks,
    })
}

/// Замеры под рукой: последние лежат в памяти, остальные на диске. Копия — те же самые.
///
/// Под замком только берут готовое и кладут новое. Считают и читают диск без него: зависший на медленном файле иначе остановил бы и того, кто пришёл ему на смену.
#[derive(Clone, Default)]
pub struct Records(Arc<Mutex<Remembered>>);

#[derive(Default)]
struct Remembered {
    /// С какой полки они. Полку очистили — номер у неё другой, и помнить прежнее нельзя.
    era: u64,
    /// Недавние стоят в конце.
    known: Vec<Known>,
}

struct Known {
    seen: SeenFilmed,
    /// Имя на диске зависит от самого файла: заменили его — старый замер по этому имени уже не найти.
    path: PathBuf,
    measured: Measured,
}

/// Отрезок ролика, каким его застали: приметы файла снимают раньше, чем его открывают, и по ним же называют замер ([`SeenFile`]).
#[derive(Clone, Debug)]
pub struct SeenFilmed {
    filmed: Filmed,
    file: SeenFile,
}

impl SeenFilmed {
    /// Ходит на диск.
    pub fn of(filmed: &Filmed) -> Result<Self> {
        Ok(Self {
            filmed: filmed.clone(),
            file: SeenFile::of(&filmed.source)?,
        })
    }

    /// Где лежит или ляжет его замер.
    fn path(&self, shelf: &SteadyShelf) -> PathBuf {
        path_by(&self.file, &shelf.folder, &self.filmed)
    }

    /// Лежит ли `inner` внутри этого отрезка того же самого файла.
    fn covers(&self, inner: &Self) -> bool {
        let (own, inner_filmed) = (&self.filmed, &inner.filmed);
        self.file == inner.file
            && own.profile == inner_filmed.profile
            && own.span.start <= inner_filmed.span.start
            && inner_filmed.span.end <= own.span.end
    }
}

impl Records {
    fn remembered(&self) -> MutexGuard<'_, Remembered> {
        // Замер попадает в память целиком: паника соседа прежних не портит.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Дальше помнят только то, что лежит на полке с этим номером.
    pub fn stand_by(&self, era: u64) {
        let mut remembered = self.remembered();
        if remembered.era != era {
            *remembered = Remembered {
                era,
                known: Vec::new(),
            };
        }
    }

    /// Готовый замер: из памяти, с диска или часть более длинного. Видео не открывает, а на диск ходит без замка.
    pub fn find(&self, shelf: &SteadyShelf, seen: &SeenFilmed) -> Option<Measured> {
        let path = seen.path(shelf);
        if let Some(measured) = self.recall(&path) {
            return Some(measured);
        }
        if let Some(record) = Record::read(&path) {
            let measured = Measured(Arc::new(record));
            self.remember(seen, path, &measured);
            return Some(measured);
        }
        // Клип укоротили: замер длинного отрезка уже знает о нём всё, смотреть файл снова незачем. А на диск кладут и часть: искать её будет другой процесс, и длинного у него под
        // рукой нет.
        let longer = self.recall_longer(seen)?;
        let part = longer.0.within(seen.filmed.span)?;
        let measured = Measured(Arc::new(part));
        self.keep(shelf, seen, &measured);
        Some(measured)
    }

    /// Кладёт замер на полку и под руку. Не лёг на диск — всё равно годится: его повторят в следующий раз.
    pub fn keep(&self, shelf: &SteadyShelf, seen: &SeenFilmed, measured: &Measured) {
        let path = seen.path(shelf);
        let kept = measured.0.write(&path).and_then(|()| {
            tidy(&shelf.folder, shelf.limit).map_err(|error| EngineError::Output {
                path: shelf.folder.clone(),
                reason: error.to_string(),
            })
        });
        self.remember(seen, path, measured);
        if let Err(error) = kept {
            eprintln!("Замер тряски не сохранён: {error}");
        }
    }

    fn recall(&self, path: &Path) -> Option<Measured> {
        let known = &mut self.remembered().known;
        let place = known.iter().position(|own| own.path == path)?;
        let own = known.remove(place);
        let measured = own.measured.clone();
        known.push(own);
        Some(measured)
    }

    /// Недавний замер, внутри которого лежит этот отрезок.
    fn recall_longer(&self, seen: &SeenFilmed) -> Option<Measured> {
        let remembered = self.remembered();
        let mut known = remembered.known.iter().rev();
        let longer = known.find(|own| own.seen.covers(seen))?;
        Some(longer.measured.clone())
    }

    fn remember(&self, seen: &SeenFilmed, path: PathBuf, measured: &Measured) {
        let known = &mut self.remembered().known;
        known.retain(|own| own.path != path);
        if known.len() >= REMEMBERED {
            known.remove(0);
        }
        known.push(Known {
            seen: seen.clone(),
            path,
            measured: measured.clone(),
        });
    }

    /// Путь для этой просьбы. Замера ещё нет — сначала делает его.
    pub fn study(
        &self,
        gpu: &Gpu,
        shelf: &SteadyShelf,
        need: &SteadyNeed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Studied> {
        let mut share = 0.0;
        let measured = match &need.by {
            SteadyBy::Camera(filmed) => {
                let mut measuring = |passed| {
                    share = passed;
                    watch(passed)
                };
                Some(self.measured(gpu, shelf, filmed, &mut measuring)?)
            }
            SteadyBy::Object { .. } => None,
        };
        solve_measured(shelf, need, measured.as_ref(), &mut || watch(share))
    }

    pub(super) fn measured(
        &self,
        gpu: &Gpu,
        shelf: &SteadyShelf,
        filmed: &Filmed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Measured> {
        let seen = SeenFilmed::of(filmed)?;
        if let Some(measured) = self.find(shelf, &seen) {
            return Ok(measured);
        }
        let measured = watch_camera(gpu, &seen, watch)?;
        self.keep(shelf, &seen, &measured);
        Ok(measured)
    }
}

/// Смотрит, как шла камера, кадр за кадром. Это и есть долгое, и ни полки, ни памяти замеров оно не занимает. `watch` получает готовую долю и отвечает, продолжать ли.
///
/// Файл заменили посреди замера — отказ: движение наполовину о прежнем, и отдавать его новому нельзя.
pub fn watch_camera(gpu: &Gpu, seen: &SeenFilmed, watch: &mut SteadyWatch<'_>) -> Result<Measured> {
    let record = measure(gpu, &seen.filmed, watch)?;
    seen.file.check()?;
    Ok(Measured(Arc::new(record)))
}

/// Путь предмета как путь камеры: если вернуть его на место, предмет встанет.
fn poses_of(frames: &[HeldFrame]) -> Vec<Pose> {
    let home = frames.first().map_or([0.0; 2], |frame| frame.place);
    let poses = frames.iter().map(|frame| Pose {
        from: frame.from,
        scene: 1,
        motion: Motion::shift([0, 1].map(|axis| frame.place[axis] - home[axis])),
        bends: [[0.0; 2]; COLUMNS * ROWS],
        is_sure: true,
    });
    poses.collect()
}

pub(super) fn measure(gpu: &Gpu, filmed: &Filmed, watch: &mut SteadyWatch<'_>) -> Result<Record> {
    let opened = StudyReader::open(
        gpu.clone(),
        filmed.source.clone(),
        filmed.profile,
        StudyDirection::Later,
        filmed.span.start,
        StudyFit::Longest(LONGEST_SIDE),
    )?;
    let Some(mut reader) = opened else {
        return Ok(Record::hopeless());
    };
    let size = reader.size();
    let mut watcher = Watcher::new(gpu.clone(), size)?;
    let whole = filmed.span.duration().as_secs_f64().max(f64::EPSILON);
    reader.walk(filmed.span, |frame| {
        let passed = frame.from.saturating_sub(filmed.span.start).as_secs_f64();
        if !watch((passed / whole).clamp(0.0, 1.0) as f32) {
            return Err(EngineError::Cancelled);
        }
        watcher.see(frame.from, &frame.picture)
    })?;
    // За что зацепиться, могло и не найтись. Это тоже итог, и второй раз тот же файл ради него не смотрят.
    Ok(Record {
        aspect: f64::from(size.height) / f64::from(size.width),
        poses: watcher.finish()?,
    })
}
