//! Путь предмета по кадрам файла.
use super::{Pose, WhenHidden};
use crate::model::{
    mask::MaskVector,
    time::{TICKS_PER_SECOND, Time},
};
use std::sync::Arc;

/// За сколько привязанное гаснет перед тем, как предмет скроется, и загорается после.
const FADE: Time = Time::from_ticks(TICKS_PER_SECOND / 5);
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

/// Предмет в одном кадре файла. Единица места — ширина картинки, ноль — её середина. Размер и
/// поворот — относительно рамки, которой предмет обвели.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathPoint {
    /// С какого момента файла виден этот кадр.
    pub from: Time,
    pub pose: Pose,
    pub trust: Trust,
}

/// Где предмет и насколько он сейчас виден: единица — виден, ноль — нет.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sight {
    pub pose: Pose,
    pub presence: f32,
}

/// Кадры, на которых предмета не видно: от `first` до `after`, не включая его.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Gap {
    first: usize,
    after: usize,
    /// Слишком короткая, чтобы что-нибудь гасить.
    is_blink: bool,
}

#[derive(Debug, PartialEq)]
struct Way {
    points: Vec<PathPoint>,
    gaps: Vec<Gap>,
}

/// Путь целиком. Копия дешёвая: история правок хранит документ целиком.
#[derive(Debug, Clone)]
pub struct MotionPath(Arc<Way>);

impl PartialEq for MotionPath {
    fn eq(&self, other: &Self) -> bool {
        // Сравнение снимков идёт на каждую правку, а путь при этом почти всегда тот же самый.
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl MotionPath {
    /// `None` — кадров нет, они стоят не по порядку или числа испорчены.
    pub fn new(mut points: Vec<PathPoint>) -> Option<Self> {
        let in_order = points.windows(2).all(|pair| pair[0].from < pair[1].from);
        if points.is_empty() || !in_order || !points.iter().all(|point| point.pose.is_sound()) {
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

    /// Положение предмета на кадре, который виден в момент файла `at`. Между кадрами ничего не
    /// додумываем: привязанное обязано стоять там же, где предмет на показанном кадре.
    /// `smoothing` — в процентах.
    pub fn sight_at(&self, at: Time, smoothing: f32, hidden: WhenHidden) -> Sight {
        let points = &self.0.points;
        let shown = points.partition_point(|point| point.from <= at).max(1) - 1;
        let presence = match hidden {
            WhenHidden::Fade => self.presence_at(at),
            WhenHidden::Wait | WhenHidden::Continue => 1.0,
        };
        Sight {
            pose: self.smooth_pose(shown, smoothing, hidden),
            presence,
        }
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

    /// Среднее по соседним кадрам. Окно всегда симметрично, иначе привязанное отставало бы.
    fn smooth_pose(&self, shown: usize, smoothing: f32, hidden: WhenHidden) -> Pose {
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
            return self.pose(shown, hidden);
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
                self.pose(index, hidden),
            )
        });
        Pose::average(weighted)
    }

    /// Положение на кадре; там, где предмета не видно, — по соседним кадрам, где он виден.
    fn pose(&self, index: usize, hidden: WhenHidden) -> Pose {
        let points = &self.0.points;
        let own = points[index].pose;
        let gaps = &self.0.gaps;
        let next = gaps.partition_point(|gap| gap.after <= index);
        let Some(gap) = gaps.get(next).filter(|gap| gap.first <= index) else {
            return own;
        };
        let before = gap.first.checked_sub(1).map(|index| points[index]);
        let after = points.get(gap.after);
        match (before, after) {
            (Some(before), _) if hidden == WhenHidden::Wait && !gap.is_blink => before.pose,
            (Some(before), Some(after)) => {
                let whole = (after.from.ticks() - before.from.ticks()) as f32;
                let passed = (points[index].from.ticks() - before.from.ticks()) as f32;
                before.pose.toward(&after.pose, passed / whole)
            }
            (None, Some(after)) if hidden == WhenHidden::Wait => after.pose,
            // Предмет больше не появится: остаётся догадка трекера по прежней скорости.
            _ => own,
        }
    }

    fn presence_at(&self, at: Time) -> f32 {
        let points = &self.0.points;
        let gaps = self.0.gaps.iter().filter(|gap| !gap.is_blink);
        let away = gaps.map(|gap| {
            // Гаснуть начинаем заранее, чтобы к исчезновению предмета уже ничего не висело.
            let before = points[gap.first].from.ticks() - at.ticks();
            let after = points
                .get(gap.after)
                .map_or(i64::MIN, |point| at.ticks() - point.from.ticks());
            before.max(after)
        });
        away.min()
            .map_or(1.0, |away| presence_beyond(Time::from_ticks(away)))
    }
}

/// Насколько виден предмет, до исчезновения которого осталось `away`.
pub(in crate::model) fn presence_beyond(away: Time) -> f32 {
    (away.ticks() as f32 / FADE.ticks() as f32).clamp(0.0, 1.0)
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

impl Pose {
    pub fn is_sound(&self) -> bool {
        let numbers = [self.place.x, self.place.y, self.scale, self.rotation];
        numbers.iter().all(|number| number.is_finite()) && self.scale > 0.0
    }

    pub(super) fn toward(&self, other: &Self, share: f32) -> Self {
        Self::average([(1.0 - share, *self), (share, *other)])
    }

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
