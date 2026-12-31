//! Сама работа: посмотреть, как шла камера, и придумать по этому плавный путь. Своего потока здесь нет: зовут её те, кто может подождать.
use super::{
    Filmed, HeldFrame, Steadied, SteadyBy, SteadyNeed,
    edges::{EdgePart, Rims, edges_of},
    grid::{COLUMNS, ROWS},
    path::solve_with_edges,
    record::{Record, path_by, path_of},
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
        Arc,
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
    let mut records = Records::default();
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

/// Пути, для которых всё уже лежит на диске, и куски краёв, без которых они приближают картинку
/// сильнее. Ни одного файла с видео здесь не открывается: после этого в том же процессе можно
/// кодировать. `None` — замера нет.
pub fn steady_known(
    shelf: &SteadyShelf,
    needs: &[SteadyNeed],
) -> (Vec<Option<Arc<Steadied>>>, Vec<EdgePart>) {
    let mut lacking: Vec<EdgePart> = Vec::new();
    let known = needs.iter().map(|need| {
        let (poses, aspect) = match &need.by {
            SteadyBy::Camera(filmed) => {
                let path = path_of(&shelf.folder, filmed).ok()?;
                let record = Record::read(&path)?;
                (record.poses, record.aspect)
            }
            SteadyBy::Object { aspect, frames } => (poses_of(frames), *aspect),
        };
        let answer = answer(shelf, need, &poses, aspect, &mut || true).ok()?;
        for part in answer.lacks {
            if !lacking.contains(&part) {
                lacking.push(part);
            }
        }
        Some(answer.steadied)
    });
    let known = known.collect();
    (known, lacking)
}

/// Придумывает путь по известному движению камеры.
fn answer(
    shelf: &SteadyShelf,
    need: &SteadyNeed,
    poses: &[Pose],
    aspect: f64,
    is_wanted: &mut dyn FnMut() -> bool,
) -> Result<Studied> {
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

/// Замеры под рукой: последние лежат в памяти, остальные на диске. Долгое здесь — только замер, и от силы стабилизации он не зависит.
#[derive(Default)]
pub struct Records {
    /// Недавние стоят в конце.
    known: Vec<Known>,
}

struct Known {
    filmed: Filmed,
    /// Имя на диске зависит от самого файла: заменили его — старый замер по этому имени уже не найти.
    path: PathBuf,
    record: Arc<Record>,
}

impl Records {
    /// Путь для этой просьбы. Замера ещё нет — сначала делает его.
    pub fn study(
        &mut self,
        gpu: &Gpu,
        shelf: &SteadyShelf,
        need: &SteadyNeed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Studied> {
        let mut share = 0.0;
        let (poses, aspect) = match &need.by {
            SteadyBy::Camera(filmed) => {
                let mut measuring = |passed| {
                    share = passed;
                    watch(passed)
                };
                let record = self.record(gpu, shelf, filmed, &mut measuring)?;
                (record.poses.clone(), record.aspect)
            }
            SteadyBy::Object { aspect, frames } => (poses_of(frames), *aspect),
        };
        answer(shelf, need, &poses, aspect, &mut || watch(share))
    }

    /// Только замер: он останется под рукой и на диске.
    pub fn measure(
        &mut self,
        gpu: &Gpu,
        shelf: &SteadyShelf,
        filmed: &Filmed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<()> {
        self.record(gpu, shelf, filmed, watch).map(drop)
    }

    fn record(
        &mut self,
        gpu: &Gpu,
        shelf: &SteadyShelf,
        filmed: &Filmed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Arc<Record>> {
        let file = SeenFile::of(&filmed.source)?;
        let path = path_by(&file, &shelf.folder, filmed);
        if let Some(place) = self.known.iter().position(|known| known.path == path) {
            let known = self.known.remove(place);
            let record = known.record.clone();
            self.known.push(known);
            return Ok(record);
        }
        // Клип укоротили: замер длинного отрезка уже знает о нём всё, смотреть файл снова незачем.
        let part = || {
            let mut known = self.known.iter().rev();
            known.find_map(|known| known.part(&shelf.folder, filmed))
        };
        let record = match Record::read(&path).or_else(part) {
            Some(record) => record,
            None => measure_and_keep(gpu, shelf, (filmed, &file, &path), watch)?,
        };
        let record = Arc::new(record);
        if self.known.len() >= REMEMBERED {
            self.known.remove(0);
        }
        self.known.push(Known {
            filmed: filmed.clone(),
            path,
            record: record.clone(),
        });
        Ok(record)
    }
}

impl Known {
    /// Замер отрезка `wanted`, если он лежит внутри этого и файл всё тот же.
    fn part(&self, folder: &Path, wanted: &Filmed) -> Option<Record> {
        let known = &self.filmed;
        let is_inside = known.source == wanted.source
            && known.profile == wanted.profile
            && known.span.start <= wanted.span.start
            && wanted.span.end <= known.span.end;
        let is_same_file = || path_of(folder, known).is_ok_and(|now| now == self.path);
        (is_inside && is_same_file()).then(|| self.record.within(wanted.span))?
    }
}

fn measure_and_keep(
    gpu: &Gpu,
    shelf: &SteadyShelf,
    (filmed, file, path): (&Filmed, &SeenFile, &Path),
    watch: &mut SteadyWatch<'_>,
) -> Result<Record> {
    let record = measure(gpu, filmed, watch)?;
    // Файл заменили посреди замера: он наполовину о прежнем, и отдавать его новому нельзя.
    file.check()?;
    // Замер, который не лёг на диск, всё равно годится: его повторят в следующий раз.
    let kept = record.write(path).and_then(|()| {
        tidy(&shelf.folder, shelf.limit).map_err(|error| EngineError::Output {
            path: shelf.folder.clone(),
            reason: error.to_string(),
        })
    });
    if let Err(error) = kept {
        eprintln!("Замер тряски не сохранён: {error}");
    }
    Ok(record)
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

/// Смотрит отрезок кадр за кадром. `watch` получает готовую долю и отвечает, продолжать ли.
pub(super) fn measure(gpu: &Gpu, filmed: &Filmed, watch: &mut SteadyWatch<'_>) -> Result<Record> {
    let opened = StudyReader::open(
        gpu.clone(),
        filmed.source.clone(),
        filmed.profile,
        StudyDirection::Later,
        filmed.span.start,
        StudyFit::Longest(LONGEST_SIDE),
    )?;
    let mut reader = opened.ok_or(EngineError::NothingToTrack)?;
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
    let poses = watcher.finish()?;
    // Ни одного кадра, на котором было бы за что зацепиться.
    if !poses.iter().any(|pose| pose.is_sure) {
        return Err(EngineError::NothingToTrack);
    }
    Ok(Record {
        aspect: f64::from(size.height) / f64::from(size.width),
        poses,
    })
}
