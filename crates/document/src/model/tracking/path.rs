//! Путь предмета по кадрам файла.
use super::{Corners, Pose, SurfaceSight, WhenHidden};
use crate::model::{
    mask::MaskVector,
    time::{TICKS_PER_SECOND, Time, TimeSpan},
};
use std::{
    hash::{Hash as _, Hasher},
    sync::Arc,
};

/// Пропажа короче этой — моргание трекера: путь через неё проходит насквозь.
pub(super) const BLINK: Time = Time::from_ticks(TICKS_PER_SECOND * 3 / 20);
/// Разброс усреднения при полном сглаживании.
const SMOOTHEST_SECONDS: f64 = 0.5;
/// Дальше стольких разбросов вклад кадра уже не заметен.
const SPREADS: f64 = 2.5;

/// Никуда не сдвинуто.
pub(in crate::model) const NOWHERE: Pose = Pose {
    place: MaskVector::ZERO,
    scale: 1.0,
    rotation: 0.0,
};

/// Насколько можно верить положению.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    Sure,
    Doubtful,
    /// Предмета не видно, положение — догадка.
    Hidden,
}

essence::essence! {
    enum Trust { Sure, Doubtful, Hidden }
}

/// Предмет в одном кадре файла. Единица места — ширина картинки, ноль — её середина. Размер и
/// поворот — относительно рамки, которой предмет обвели.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathPoint {
    /// С какого момента файла виден этот кадр.
    pub from: Time,
    pub pose: Pose,
    /// Углы рамки на поверхности предмета. Без наклона к камере они стоят там же, где поставила
    /// бы их `pose`.
    pub surface: Corners,
    /// Подтверждён ли наклон. Место и размер могут быть верны и без него.
    pub is_surface_sure: bool,
    pub trust: Trust,
}

essence::essence! {
    struct PathPoint { from, pose, surface, is_surface_sure, trust }
}

impl PathPoint {
    /// Отпечаток до последнего бита.
    pub(in crate::model) fn hash_exactly(&self, print: &mut impl Hasher) {
        let Self {
            from,
            pose:
                Pose {
                    place,
                    scale,
                    rotation,
                },
            surface: Corners(corners),
            is_surface_sure,
            trust,
        } = self;
        let pose = [place.x, place.y, *scale, *rotation];
        let corners = corners.map(|corner| [corner.x, corner.y].map(f32::to_bits));
        (from.ticks(), pose.map(f32::to_bits), corners).hash(print);
        (*is_surface_sure, *trust as u8).hash(print);
    }
}

/// Где предмет и насколько он сейчас виден: единица — виден, ноль — нет.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sight {
    pub pose: Pose,
    pub surface: SurfaceSight,
    pub presence: f32,
    /// Кадр файла, на котором предмет так стоит.
    pub moment: Time,
}

/// Кадры, на которых предмета не видно: от `first` до `after`, не включая его.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Gap {
    first: usize,
    after: usize,
    /// Слишком короткая, чтобы что-нибудь гасить.
    is_blink: bool,
}

essence::essence! {
    struct Gap { first, after, is_blink }
}

/// Отрезок файла, где предмета не видно.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::model) struct Absence {
    pub(in crate::model) from: Time,
    /// С какого кадра он виден снова. `None` — больше не появится.
    pub(in crate::model) until: Option<Time>,
}

#[derive(Debug, PartialEq)]
struct Way {
    points: Vec<PathPoint>,
    gaps: Vec<Gap>,
}

essence::essence! {
    struct Way { points, gaps }
}

/// Путь целиком. Копия дешёвая: история правок хранит документ целиком.
#[derive(Debug, Clone)]
pub struct MotionPath(Arc<Way>);

essence::essence! { struct MotionPath(own) }

impl PartialEq for MotionPath {
    fn eq(&self, other: &Self) -> bool {
        // Сравнение снимков идёт на каждую правку, а путь при этом почти всегда тот же самый.
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl MotionPath {
    /// Один ли это путь в памяти.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// `None` — кадров нет, они стоят не по порядку или числа испорчены.
    pub fn new(mut points: Vec<PathPoint>) -> Option<Self> {
        let in_order = points.windows(2).all(|pair| pair[0].from < pair[1].from);
        let is_sound = |point: &PathPoint| point.pose.is_sound() && point.surface.sound().is_some();
        if points.is_empty() || !in_order || !points.iter().all(is_sound) {
            return None;
        }
        // Полный оборот у трекера начинается заново с минус 180: здесь он идёт без скачка.
        for index in 1..points.len() {
            let before = points[index - 1].pose.rotation;
            let turn = &mut points[index].pose.rotation;
            *turn -= ((*turn - before) / 360.0).round() * 360.0;
        }
        let gaps = gaps_in(&points);
        Some(Self(Arc::new(Way { points, gaps })))
    }

    pub fn points(&self) -> &[PathPoint] {
        &self.0.points
    }

    /// Кадры, которые начинаются на этом отрезке.
    pub(in crate::model) fn points_within(&self, span: TimeSpan) -> &[PathPoint] {
        let points = self.points();
        let first = points.partition_point(|point| point.from < span.start());
        let next = points.partition_point(|point| point.from < span.end());
        &points[first..next.max(first)]
    }

    /// Положение предмета на кадре, который виден в момент файла `at`. Между кадрами ничего не
    /// додумываем: привязанное обязано стоять там же, где предмет на показанном кадре.
    /// `smoothing` — в процентах.
    pub fn shown_pose(&self, at: Time, smoothing: f32, hidden: WhenHidden) -> Pose {
        self.shown_as(at, smoothing, hidden, |point| point.pose)
    }

    /// То же, но каждый кадр сначала переводит `pick`: сглаживают то, что видит зритель, а не то,
    /// что снято.
    pub(in crate::model) fn shown_as<T: Blend>(
        &self,
        at: Time,
        smoothing: f32,
        hidden: WhenHidden,
        pick: impl Fn(&PathPoint) -> T,
    ) -> T {
        self.smooth(self.shown(at), smoothing, hidden, &pick)
    }

    /// Углы рамки на поверхности предмета, по тем же правилам.
    pub fn shown_surface(&self, at: Time, smoothing: f32, hidden: WhenHidden) -> Corners {
        self.shown_as(at, smoothing, hidden, |point| point.surface)
    }

    /// Подтверждён ли наклон на кадре, который виден в момент файла `at`.
    pub fn is_surface_sure_at(&self, at: Time) -> bool {
        self.0.points[self.shown(at)].is_surface_sure
    }

    /// С какого момента файла виден кадр, который показывают в момент `at`.
    pub fn frame_from(&self, at: Time) -> Time {
        self.points()[self.shown(at)].from
    }

    /// Видно ли предмет в момент файла `at`.
    pub(super) fn is_seen_at(&self, at: Time) -> bool {
        self.trust_at(at)
            .is_some_and(|trust| trust != Trust::Hidden)
    }

    /// Номер кадра, который виден в момент файла `at`.
    fn shown(&self, at: Time) -> usize {
        let points = &self.0.points;
        points.partition_point(|point| point.from <= at).max(1) - 1
    }

    /// Насколько трекер уверен на кадре, который виден в момент файла `at`. `None` — этой части
    /// файла он не смотрел.
    pub fn trust_at(&self, at: Time) -> Option<Trust> {
        let points = &self.0.points;
        let next = points.partition_point(|point| point.from <= at);
        let shown = points.get(next.checked_sub(1)?)?;
        (at < self.end()).then_some(shown.trust)
    }

    /// Когда кончается последний кадр. Сам путь этого не знает: считаем его не длиннее прежнего,
    /// а единственный кадр — бесконечным.
    pub(super) fn end(&self) -> Time {
        match self.points() {
            [.., before, last] => Time::from_ticks(2 * last.from.ticks() - before.from.ticks()),
            _ => Time::from_ticks(i64::MAX),
        }
    }

    /// Какую часть файла он прошёл. У единственного кадра конца нет.
    pub fn span(&self) -> TimeSpan {
        let first = self.points().first().map_or(Time::ZERO, |point| point.from);
        TimeSpan::new(first, self.end())
    }

    /// Среднее по соседним кадрам. Окно всегда симметрично, иначе привязанное отставало бы.
    fn smooth<T: Blend>(
        &self,
        shown: usize,
        smoothing: f32,
        hidden: WhenHidden,
        pick: &impl Fn(&PathPoint) -> T,
    ) -> T {
        let points = &self.0.points;
        let seconds = |index: usize| {
            (points[index].from.ticks() - points[shown].from.ticks()) as f64
                / TICKS_PER_SECOND as f64
        };
        let spread = SMOOTHEST_SECONDS * f64::from(smoothing.clamp(0.0, 100.0)) / 100.0;
        let reach = (spread * SPREADS)
            .min(-seconds(0))
            .min(seconds(points.len() - 1));
        if reach <= 0.0 {
            return self.settled(shown, hidden, pick);
        }
        let first = (0..shown)
            .rev()
            .take_while(|index| -seconds(*index) <= reach)
            .last()
            .unwrap_or(shown);
        let later = (first..points.len()).take_while(|index| seconds(*index) <= reach);
        let weighted = later.map(|index| {
            let share = seconds(index) / spread;
            (
                (-0.5 * share * share).exp() as f32,
                self.settled(index, hidden, pick),
            )
        });
        T::average(weighted)
    }

    /// Положение на кадре; там, где предмета не видно, — по соседним кадрам, где он виден.
    fn settled<T: Blend>(
        &self,
        index: usize,
        hidden: WhenHidden,
        pick: &impl Fn(&PathPoint) -> T,
    ) -> T {
        let points = &self.0.points;
        let own = pick(&points[index]);
        let gaps = &self.0.gaps;
        let next = gaps.partition_point(|gap| gap.after <= index);
        let Some(gap) = gaps.get(next).filter(|gap| gap.first <= index) else {
            return own;
        };
        let before = gap.first.checked_sub(1).map(|index| points[index]);
        let after = points.get(gap.after);
        match (before, after) {
            (Some(before), _) if hidden == WhenHidden::Wait && !gap.is_blink => pick(&before),
            (Some(before), Some(after)) => {
                let whole = (after.from.ticks() - before.from.ticks()) as f32;
                let passed = (points[index].from.ticks() - before.from.ticks()) as f32;
                pick(&before).toward(&pick(after), passed / whole)
            }
            (None, Some(after)) if hidden == WhenHidden::Wait => pick(after),
            // Предмет больше не появится: остаётся догадка трекера по прежней скорости.
            _ => own,
        }
    }

    /// Когда предмета не видно, во времени файла. Моргания трекера сюда не входят.
    pub(in crate::model) fn absences(&self) -> impl Iterator<Item = Absence> {
        let points = &self.0.points;
        let gaps = self.0.gaps.iter().filter(|gap| !gap.is_blink);
        gaps.map(|gap| Absence {
            from: points[gap.first].from,
            until: points.get(gap.after).map(|point| point.from),
        })
    }
}

fn gaps_in(points: &[PathPoint]) -> Vec<Gap> {
    let mut gaps = Vec::new();
    let mut index = 0;
    while index < points.len() {
        if points[index].trust != Trust::Hidden {
            index += 1;
            continue;
        }
        let first = index;
        while index < points.len() && points[index].trust == Trust::Hidden {
            index += 1;
        }
        let is_between = first > 0 && index < points.len();
        gaps.push(Gap {
            first,
            after: index,
            is_blink: is_between
                && points[index].from.ticks() - points[first].from.ticks() < BLINK.ticks(),
        });
    }
    gaps
}

/// То, что умеет плавно переходить одно в другое.
pub(in crate::model) trait Blend: Copy {
    fn average(parts: impl IntoIterator<Item = (f32, Self)>) -> Self;

    fn toward(&self, other: &Self, share: f32) -> Self {
        Self::average([(1.0 - share, *self), (share, *other)])
    }
}

impl Blend for Corners {
    fn average(parts: impl IntoIterator<Item = (f32, Self)>) -> Self {
        let (mut whole, mut sum) = (0.0, Self::ZERO);
        for (weight, corners) in parts {
            whole += weight;
            sum = sum.plus(corners.times(weight));
        }
        sum.times(1.0 / whole)
    }
}

impl Pose {
    pub fn is_sound(&self) -> bool {
        let numbers = [self.place.x, self.place.y, self.scale, self.rotation];
        numbers.iter().all(|number| number.is_finite()) && self.scale > 0.0
    }
}

impl Blend for Pose {
    /// Размер усредняем как множитель: между половиной и двойным стоит единица.
    fn average(poses: impl IntoIterator<Item = (f32, Self)>) -> Self {
        let (mut whole, mut place) = (0.0, MaskVector::ZERO);
        let (mut growth, mut rotation) = (0.0, 0.0);
        for (weight, pose) in poses {
            whole += weight;
            place = place.plus(pose.place.times(weight));
            growth += pose.scale.ln() * weight;
            rotation += pose.rotation * weight;
        }
        Self {
            place: place.times(1.0 / whole),
            scale: (growth / whole).exp(),
            rotation: rotation / whole,
        }
    }
}
