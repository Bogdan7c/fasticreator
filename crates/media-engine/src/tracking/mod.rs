//! Трекинг: где предмет был в каждом кадре файла, какого размера и как повёрнут.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `motion` | Одно движение на все точки; арифметика без видеокарты |
//! | `eye` | Приметные точки и их поиск на видеокарте |
//! | `follower` | Память о виде предмета, доверие к ответу, поиск после потери |
//! | `surface` | Наклон предмета к камере: где на экране углы его рамки |
//! | `guide` | Когда спросить нейросеть и что её ответ значит |
//! | `worker` | Работа в фоне, прогресс и отмена |
//!
//! Ответ живёт во времени файла и в долях ширины его картинки, поэтому не зависит ни от монтажа,
//! ни от размера проекта.
pub(crate) mod eye;
mod follower;
mod guide;
#[cfg(test)]
mod guide_tests;
pub(crate) mod motion;
#[cfg(test)]
pub(crate) mod steady_tests;
pub(crate) mod surface;
#[cfg(test)]
mod surface_video_tests;
#[cfg(test)]
pub(crate) mod tests;
mod worker;

pub use guide::{LookPace, Recognition};
pub use worker::{Tracker, TrackingProgress};

use crate::{
    error::Result,
    render::study::{StudyDirection, StudyFit, StudyReader},
    time::{MediaRange, MediaTime},
    timeline::PixelSize,
};
use color::Profile;
pub(crate) use eye::numbers;
use eye::{Area, Eye};
use follower::{Follower, Position};
use gpu::Gpu;
use guide::{Guide, HireScout};
use motion::Motion;
use neural::Neural;
use projection::Quad;
use std::path::PathBuf;

/// Крупнее кадр не разбираем: точность уже меньше десятой доли пикселя.
const LONGEST_SIDE: u32 = 1920;

/// Рамка вокруг предмета. Единица длины — ширина картинки, ноль — её середина, y растёт вниз.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    pub center: [f64; 2],
    pub size: [f64; 2],
    pub rotation_degrees: f64,
}

/// Насколько трекер уверен.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Sure,
    /// Предмет найден, но узнать его удалось лишь по немногим точкам.
    Doubtful,
    /// Предмета не видно. Положение — догадка по прежней скорости.
    Hidden,
}

/// Предмет в одном кадре.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sighting {
    /// С какого момента файла виден этот кадр.
    pub from: MediaTime,
    pub center: [f64; 2],
    /// Во сколько раз предмет больше, чем в рамке заказа.
    pub scale: f64,
    /// На сколько он повёрнут относительно рамки заказа.
    pub rotation_degrees: f64,
    /// Углы рамки заказа на поверхности предмета. У неплоского предмета и там, где точек не
    /// хватает, они едут как целое вместе с местом, размером и поворотом.
    pub surface: Quad,
    /// Подтверждён ли наклон. `false` — предмет не плоский, повернулся ребром или смазан.
    pub is_surface_sure: bool,
    pub trust: Trust,
}

/// Что и где отследить.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackOrder {
    pub file: PathBuf,
    /// Профиль съёмки, который назвал владелец.
    pub profile: Option<Profile>,
    /// Кадр, на котором обведён предмет.
    pub at: MediaTime,
    pub outline: Outline,
    /// Часть файла, которая нужна. Кадр с рамкой лежит внутри неё.
    pub span: MediaRange,
    /// Нейросеть в помощь трекеру. `None` — справляется сам.
    pub recognition: Option<Recognition>,
}

/// Нужен ли ещё ответ. Спрашивают после каждого кадра и всё время, пока ждут чужого: модель с диска, очередь нейросетей. По этим вопросам и
/// видно, что поиск не завис.
pub type IsWanted<'a> = &'a dyn Fn() -> bool;

/// Перевод между долями ширины картинки и её пикселями.
#[derive(Clone, Copy)]
struct Ruler {
    width: f64,
    middle: [f64; 2],
}

impl Ruler {
    fn new(size: PixelSize) -> Self {
        let sides = [f64::from(size.width), f64::from(size.height)];
        Self {
            width: sides[0],
            middle: sides.map(|side| side / 2.0),
        }
    }

    fn area(&self, outline: &Outline) -> Area {
        let (sin, cos) = outline.rotation_degrees.to_radians().sin_cos();
        let [across, down] = outline.size.map(|side| side * self.width / 2.0);
        Area {
            center: [0, 1].map(|axis| outline.center[axis] * self.width + self.middle[axis]),
            across: [cos * across, sin * across],
            down: [-sin * down, cos * down],
        }
    }

    fn sighting(&self, from: MediaTime, home: &Area, position: Position) -> Sighting {
        let share =
            |place: [f64; 2]| [0, 1].map(|axis| (place[axis] - self.middle[axis]) / self.width);
        Sighting {
            from,
            center: share(position.motion.apply(home.center)),
            surface: position.surface.map(share),
            is_surface_sure: position.is_surface_sure,
            scale: position.motion.scale(),
            rotation_degrees: position.motion.rotation_degrees(),
            trust: position.trust,
        }
    }
}

/// Ведёт предмет сначала до конца заказанной части, затем от рамки назад к её началу.
///
/// `report` получает каждый кадр и готовую долю работы. Кадры назад приходят в обратном порядке времени. Стал ответ не нужен — поиск
/// бросают: [`EngineError::Cancelled`](crate::error::EngineError::Cancelled).
pub fn track(
    gpu: &Gpu,
    neural: &Neural,
    order: &TrackOrder,
    is_wanted: IsWanted<'_>,
    report: &mut dyn FnMut(Sighting, f32),
) -> Result<()> {
    let scouts = || guide::hire(gpu, neural, order.recognition.as_ref(), is_wanted);
    track_with(gpu, order, (&scouts, is_wanted), report)
}

fn track_with(
    gpu: &Gpu,
    order: &TrackOrder,
    (scouts, is_wanted): (HireScout<'_>, IsWanted<'_>),
    report: &mut dyn FnMut(Sighting, f32),
) -> Result<()> {
    let whole = order.span.duration().ticks().max(1) as f32;
    let ahead = order.span.end.saturating_sub(order.at).ticks() as f32;
    for direction in [StudyDirection::Later, StudyDirection::Earlier] {
        let mut report = |sighting: Sighting| {
            let passed = (sighting.from.ticks() - order.at.ticks()).abs() as f32;
            let done = match direction {
                StudyDirection::Later => passed,
                StudyDirection::Earlier => ahead + passed,
            };
            report(sighting, (done / whole).clamp(0.0, 1.0));
            // Показанный кадр — удобное место бросить: дальше начинается следующий.
            is_wanted()
        };
        track_one_way(gpu, order, direction, scouts, &mut report)?;
    }
    Ok(())
}

fn track_one_way(
    gpu: &Gpu,
    order: &TrackOrder,
    direction: StudyDirection,
    scouts: HireScout<'_>,
    report: &mut dyn FnMut(Sighting) -> bool,
) -> Result<()> {
    use crate::error::EngineError::{Cancelled, NothingToTrack};
    let (file, start) = (order.file.clone(), order.at);
    let opened = StudyReader::open(
        gpu.clone(),
        file,
        order.profile,
        direction,
        start,
        StudyFit::Longest(LONGEST_SIDE),
    )?;
    let mut reader = opened.ok_or(NothingToTrack)?;
    let size = reader.size();
    let ruler = Ruler::new(size);
    let home = ruler.area(&order.outline);
    let first = reader.frame(start)?.ok_or(NothingToTrack)?;
    let eye = Eye::new(gpu.clone(), [size.width, size.height])?;
    let sides = [f64::from(size.width), f64::from(size.height)];
    let guided = match scouts()? {
        Some(scout) => Guide::start(scout, sides, &first.picture, &home)?,
        None => None,
    };
    let mut follower = Follower::start(eye, &first.picture, home, guided)?;
    if direction == StudyDirection::Later {
        let still = Position {
            motion: Motion::STILL,
            surface: home.corners(),
            is_surface_sure: true,
            trust: Trust::Sure,
        };
        if !report(ruler.sighting(first.from, &home, still)) {
            return Err(Cancelled);
        }
    }
    let mut shown = first;
    loop {
        // Следующий вопрос — про кадр сразу за показанным.
        let next = match direction {
            StudyDirection::Later => shown.until,
            StudyDirection::Earlier => {
                Some(MediaTime::from_ticks(shown.from.ticks() - 1)).filter(|at| at.ticks() >= 0)
            }
        };
        let is_wanted = |at: &MediaTime| match direction {
            StudyDirection::Later => *at < order.span.end,
            StudyDirection::Earlier => *at >= order.span.start,
        };
        let Some(at) = next.filter(is_wanted) else {
            return Ok(());
        };
        let Some(frame) = reader.frame(at)? else {
            return Ok(());
        };
        // Файл кончился: читатель удерживает последний кадр.
        if frame.from == shown.from {
            return Ok(());
        }
        let position = follower.step(&frame.picture)?;
        if !report(ruler.sighting(frame.from, &home, position)) {
            return Err(Cancelled);
        }
        shown = frame;
    }
}
