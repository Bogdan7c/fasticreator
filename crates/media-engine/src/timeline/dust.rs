//! Частицы: снег, искры, конфетти.
//!
//! Состояние каждой живёт в видеопамяти, а отсюда приходят короткие записи: сколько частиц родилось на шаге,
//! откуда и что на них действует. Записей одна на шаг, сколько бы ни было частиц.
//!
//! Частицы не знают друг о друге, поэтому кадр зависит только от шагов за одну самую долгую жизнь: прыжок в
//! любое место стоит одинаково мало.
mod history;
mod neighbours;

pub(crate) use history::{History, ToldStep};
use neighbours::Prints;
pub use neighbours::{DustLanding, DustMeeting, DustNeighbours, LandingKind};
pub(crate) use neighbours::{Sight, SightRole};

use super::{DustRide, Guide, GuideLead, Moment};
use crate::{
    stacks::Printer,
    time::{MediaTime, TICKS_PER_SECOND},
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Шагов расчёта в секунде. Это не настройка: от частоты кадров проекта картинка зависеть не должна, а при
/// другом шаге те же ручки дали бы другое движение.
pub const STEPS_PER_SECOND: i64 = 60;

/// Тиков в одном шаге расчёта.
const STEP_TICKS: i64 = TICKS_PER_SECOND / STEPS_PER_SECOND;

/// Больше частиц сразу не бывает: предел видеопамяти и времени, а не вкуса.
pub const MOST_GRAINS: u32 = 1_000_000;

/// Больше сил разом шейдер не спрашивает: каждая частица складывает их все на каждом шаге.
pub const MOST_FORCES: usize = 16;

/// Откуда частицы появляются.
#[derive(Clone, Debug, PartialEq)]
pub enum DustOrigin {
    Point,
    /// Отрезок шириной в первую из сторон.
    Line,
    Ellipse,
    Box,
    /// Край чужой фигуры или линия.
    Edge(Arc<Guide>),
    /// Всё, что внутри чужой фигуры.
    Inside(Arc<Guide>),
    /// Край картинки из [`DustNeighbours::born_on`].
    PictureEdge,
    /// Любая точка на ней.
    PictureInside,
}

impl DustOrigin {
    pub(crate) fn guide(&self) -> Option<&Arc<Guide>> {
        match self {
            Self::Edge(guide) | Self::Inside(guide) => Some(guide),
            Self::Point
            | Self::Line
            | Self::Ellipse
            | Self::Box
            | Self::PictureEdge
            | Self::PictureInside => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DustPush {
    /// Тянет к своей середине; отрицательная сила отталкивает.
    Attract,
    /// Закручивает вокруг себя.
    Vortex,
    /// Дует в одну сторону.
    Blow,
}

/// Сила со своим местом на картинке. Мягко сходит на нет к краю.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DustForce {
    pub push: DustPush,
    pub place: [f64; 2],
    pub radius: f64,
    /// Пикселей в секунду за секунду у притяжения, пикселей в секунду у ветра и вихря.
    pub strength: f64,
    pub direction_degrees: f64,
}

/// Всё, что расчёту нужно знать об одном шаге. Места — в пикселях проекта от середины клипа.
#[derive(Clone, Debug, PartialEq)]
pub struct DustStep {
    /// Сколько частиц рождается в секунду и сколько ещё сразу, одним залпом.
    pub rate: f64,
    pub burst: u32,
    pub origin: DustOrigin,
    pub place: [f64; 2],
    pub sides: [f64; 2],
    pub turn_degrees: f64,
    /// Толщина облака вдоль взгляда.
    pub depth: f64,
    /// Дальние частицы рождаются на большей площади: на экране облако закрывает одно и то же место.
    pub fills_view: bool,
    /// Улетевшее за один конец линии или прямоугольника возвращается с другого: ветер не оставит в кадре пустого угла.
    pub wraps: bool,
    /// С какого расстояния на облако смотрят.
    pub camera: f64,
    pub direction_degrees: f64,
    /// Разлёт в обе стороны от направления.
    pub spread_degrees: f64,
    pub speed: f64,
    /// Доля, на которую скорость бывает меньше или больше.
    pub speed_random: f64,
    pub life: f64,
    pub life_random: f64,
    pub wind: [f64; 2],
    /// Насколько быстро частица подхватывает ветер: доля за секунду, без предела.
    pub drag: f64,
    pub gravity: [f64; 2],
    /// Завихрения воздуха: скорость, размер и как быстро они меняются.
    pub swirl: f64,
    pub swirl_size: f64,
    pub swirl_pace: f64,
    /// Собственные силы облака: они ездят вместе с ним.
    pub forces: Vec<DustForce>,
    /// Силы кадра: облако увезли, а они остались.
    pub outer: Vec<DustForce>,
    /// Что вокруг облака на этом шаге. `None` — облако ни с кем не встречается.
    pub meeting: Option<DustMeeting>,
    /// Кто везёт чужую фигуру из [`Self::origin`]. `None` — она стоит там, где её нарисовали.
    pub lead: Option<GuideLead>,
    /// Тело, которое везёт облако. Всё остальное в записи — о том, где оно было бы без физики. `None` — его не везут.
    pub ride: Option<DustRide>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DustShape {
    Soft,
    Disc,
    Square,
    Flake,
    Ring,
    Spark,
    /// Картинка из [`DustNeighbours::picture`].
    Picture,
}

/// Откуда частица берёт цвет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DustColoring {
    /// Идёт по градиенту, пока живёт.
    OverLife,
    /// Каждой достаётся своё место градиента.
    Mixed,
}

/// Цвета градиента через равные промежутки.
pub const DUST_COLORS: usize = 32;

/// Как частицы нарисованы в этот момент. Размеры — в пикселях проекта.
#[derive(Clone, Debug, PartialEq)]
pub struct DustLook {
    pub shape: DustShape,
    pub size: f64,
    pub size_random: f64,
    /// Доля размера, которая останется к концу жизни.
    pub size_end: f64,
    /// Доли жизни, за которые частица проступает и гаснет.
    pub fade_in: f64,
    pub fade_out: f64,
    /// На сколько секунд своего пути частица вытянута.
    pub stretch: f64,
    /// Градусов в секунду в обе стороны.
    pub spin: f64,
    /// Кувыркается, как бумажка: доля от нуля до единицы.
    pub tumble: f64,
    /// Мягкость края и сколько её добавляет расстояние от середины облака, в пикселях.
    pub softness: f64,
    pub depth_blur: f64,
    pub depth: f64,
    pub camera: f64,
    pub coloring: DustColoring,
    pub colors: Arc<[[f32; 4]; DUST_COLORS]>,
    pub opacity: f64,
    /// Где в толще облака стоят те, кто закрывает собой дальние частицы, и с какого расстояния от них — уже дальние.
    pub stands_at: f64,
    pub hides_from: f64,
}

/// То, что известно о расчёте заранее. Сменилось — всё считается заново.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DustPlan {
    /// Сколько частиц живёт одновременно, самое большее.
    pub crowd: u32,
    /// Самая долгая жизнь, секунды.
    pub longest_life: f64,
    pub seed: u32,
}

/// Отвечает движку, что происходит с частицами.
pub trait DustSource: Send + Sync + std::fmt::Debug {
    fn plan(&self, shown: Moment<'_>) -> DustPlan;
    /// Часы расчёта: сколько тиков прошло от его начала. Они бывают старше клипа: снег начался до него.
    fn clock(&self, at: Moment<'_>) -> i64;
    /// Запись шага: он идёт от `number` до `number + 1` шестидесятой. `shown` — показанный момент.
    fn step(&self, number: u32, shown: Moment<'_>) -> DustStep;
    fn look_at(&self, at: Moment<'_>) -> DustLook;
    /// Где в кадре проекта лежит картинка частицы: середина и стороны. `None` — её сейчас нет.
    fn picture_place(&self, at: Moment<'_>) -> Option<[f64; 4]>;
    /// Зависят ли записи от показанного момента: ручки ведёт монтаж снаружи.
    fn listens_outside(&self) -> bool;
}

/// Место на часах расчёта.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DustClock {
    /// Сколько шагов пройдено целиком.
    pub(crate) step: u32,
    /// Сколько секунд прошло после последнего.
    pub(crate) ahead: f64,
}

/// Частицы клипа вместе с записями всех шагов, которые уже спрашивали: их читают и кадр, и отпечатки
/// склеек, а спрашивать ручки заново каждый раз дорого.
#[derive(Clone, Debug)]
pub struct DustContent(Arc<Told>);

#[derive(Debug)]
struct Told {
    source: Box<dyn DustSource>,
    neighbours: DustNeighbours,
    prints: Mutex<Prints>,
    history: Mutex<History>,
}

impl DustContent {
    pub fn new(source: impl DustSource + 'static, neighbours: DustNeighbours) -> Self {
        Self(Arc::new(Told {
            source: Box::new(source),
            neighbours,
            prints: Mutex::default(),
            history: Mutex::default(),
        }))
    }

    /// Больше предела частиц не бывает, что бы ни просил источник.
    /// Запись одного шага, какой её отдаёт монтаж.
    pub fn step_at(&self, number: u32, shown: Moment<'_>) -> DustStep {
        self.0.source.step(number, shown)
    }

    pub(crate) fn plan(&self, shown: Moment<'_>) -> DustPlan {
        let plan = self.0.source.plan(shown);
        DustPlan {
            crowd: plan.crowd.min(MOST_GRAINS),
            ..plan
        }
    }

    pub(crate) fn look_at(&self, at: Moment<'_>) -> DustLook {
        self.0.source.look_at(at)
    }

    /// Клипы, на которые частицы смотрят. На своих дорожках их может и не быть.
    pub(crate) fn neighbours(&self) -> &DustNeighbours {
        &self.0.neighbours
    }

    pub(crate) fn picture_place(&self, at: Moment<'_>) -> Option<[f64; 4]> {
        self.0.source.picture_place(at)
    }

    pub(crate) fn clock(&self, at: Moment<'_>) -> DustClock {
        let ticks = self.0.source.clock(at).max(0);
        DustClock {
            // Двух лет расчёта не бывает: дальше часы просто стоят.
            step: u32::try_from(ticks / STEP_TICKS).unwrap_or(u32::MAX),
            ahead: MediaTime::from_ticks(ticks % STEP_TICKS).as_secs_f64(),
        }
    }

    /// Сколько секунд расчёта проходит между двумя моментами.
    pub(crate) fn passed(&self, from: Moment<'_>, to: Moment<'_>) -> f64 {
        let passed = self.0.source.clock(to) - self.0.source.clock(from);
        MediaTime::from_ticks(passed.max(0)).as_secs_f64()
    }

    /// Даёт прочесть записи первых `count` шагов.
    pub(crate) fn read<R>(
        &self,
        count: u32,
        shown: Moment<'_>,
        read: impl FnOnce(&History) -> R,
    ) -> R {
        let source = self.0.source.as_ref();
        let neighbours = &self.0.neighbours;
        let mut printer = Printer::default();
        // Паника соседа записи не портит: шаг попадает в них целиком.
        let mut prints = held(&self.0.prints);
        let is_changed = prints.ask_again(neighbours, &mut printer);
        let mut print = |role, at| prints.print((neighbours, &mut printer), role, at);
        if source.listens_outside() {
            // Ручки снаружи отвечают по-своему в каждый показанный момент: запоминать нечего.
            let mut history = History::default();
            history.reach(source, &mut print, count, shown);
            return read(&history);
        }
        let mut history = held(&self.0.history);
        if is_changed {
            // Маску досчитали: шаги, которые её ждали, пройдут иначе.
            *history = History::default();
        }
        history.reach(source, &mut print, count, shown);
        read(&history)
    }
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "dust/tests.rs"]
mod tests;
