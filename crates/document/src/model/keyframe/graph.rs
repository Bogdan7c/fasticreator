//! Ход ручки как график: высота ключа, скорость и усы кривой.
//!
//! У числа высота — само значение. У места клипа — пройденный путь: по нему видно и ход, и
//! остановки, а X и Y по отдельности ничего не говорят. У цвета и формы высоты нет, и график
//! показывает, какая доля пути до следующего ключа пройдена.
use super::{Curve, CurveHandle, Cycle, Easing, Heading, MotionPath, ShownKey, TrackRef, Whisker};
use crate::model::time::Time;

/// Что отложено вверх.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Height {
    /// Значение ручки: ключ двигают и вверх.
    Value,
    /// Путь по кадру в пикселях: его меняют в самом кадре.
    Distance,
    /// Номер ключа: ручка меняется целиком, а не на сколько-то.
    Steps,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphKey {
    pub at: Time,
    pub level: f64,
    pub easing: Easing,
}

/// График одной ручки.
#[derive(Debug, Clone, PartialEq)]
pub struct Graph {
    keys: Vec<GraphKey>,
    height: Height,
    cycle: Option<Cycle>,
}

/// Где стоит кончик уса.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tip {
    /// Секунды от начала клипа.
    pub seconds: f64,
    pub level: f64,
    /// Скорость у ключа, единицы в секунду.
    pub speed: f64,
}

/// Куда ведут ус.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pull {
    /// На графике значений: время и высота.
    ToLevel { seconds: f64, level: f64 },
    /// На графике скорости: время и скорость.
    ToSpeed { seconds: f64, speed: f64 },
}

/// Что делает второй ус того же ключа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtherHandle {
    /// Скорость с обеих сторон ключа одна: ход остаётся плавным.
    Follows,
    Stays,
}

/// Короче этого ус скорости не показать: она ушла бы в бесконечность.
const SHORTEST: f64 = 0.001;
/// С такой разницей скоростей ход через ключ ещё выглядит плавным.
const SMOOTH: f64 = 0.01;

impl Graph {
    pub fn of(track: TrackRef<'_>) -> Self {
        let keys = track.keys();
        let (levels, height) = match track {
            TrackRef::Path(points) => {
                let path = MotionPath::new(points.clone());
                let mut passed = 0.0;
                let lengths = path.spans().map(|span| {
                    passed += f64::from(span.length());
                    passed
                });
                let lengths: Vec<f64> = std::iter::once(0.0).chain(lengths).collect();
                (lengths, Height::Distance)
            }
            _ => {
                let values: Option<Vec<f64>> =
                    keys.iter().map(|key| key.value.map(f64::from)).collect();
                match values {
                    Some(values) => (values, Height::Value),
                    None => (
                        (0..keys.len()).map(|index| index as f64).collect(),
                        Height::Steps,
                    ),
                }
            }
        };
        let with_level = |(key, level): (ShownKey, f64)| GraphKey {
            at: key.at,
            level,
            easing: key.easing,
        };
        Self {
            keys: keys.into_iter().zip(levels).map(with_level).collect(),
            height,
            cycle: track.cycle(),
        }
    }

    pub fn keys(&self) -> &[GraphKey] {
        &self.keys
    }

    pub const fn height(&self) -> Height {
        self.height
    }

    /// Повтор после последнего ключа.
    pub const fn cycle(&self) -> Option<Cycle> {
        self.cycle
    }

    /// Ход в момент `at`: до первого ключа и после последнего значение стоит или повторяется.
    pub fn at(&self, at: Time) -> Option<Tip> {
        let (place, heading) = match self.cycle {
            Some(cycle) => cycle.folded(at),
            None => (at, Heading::Forth),
        };
        let seconds = at.as_secs_f64();
        let still = |key: &GraphKey| Tip {
            seconds,
            level: key.level,
            speed: 0.0,
        };
        let next = self.keys.partition_point(|key| key.at <= place);
        let Some(index) = next.checked_sub(1) else {
            return self.keys.first().map(still);
        };
        let Some(following) = self.keys.get(next) else {
            return self.keys.last().map(still);
        };
        let from = self.keys[index].at.as_secs_f64();
        let length = following.at.as_secs_f64() - from;
        let tip = self.point(index, (place.as_secs_f64() - from) / length)?;
        let speed = match heading {
            Heading::Forth => tip.speed,
            Heading::Back => -tip.speed,
        };
        Some(Tip {
            seconds,
            speed,
            ..tip
        })
    }

    pub fn index_of(&self, at: Time) -> Option<usize> {
        self.keys.iter().position(|key| key.at == at)
    }

    /// Отрезок от ключа `index` к следующему: сколько секунд он длится и на сколько поднимается.
    fn stretch(&self, index: usize) -> Option<(f64, f64)> {
        let (from, to) = (self.keys.get(index)?, self.keys.get(index + 1)?);
        let seconds = to.at.as_secs_f64() - from.at.as_secs_f64();
        Some((seconds, to.level - from.level))
    }

    /// Точка отрезка `index` в доле времени `share`: секунды, высота и скорость.
    pub fn point(&self, index: usize, share: f64) -> Option<Tip> {
        let (length, rise) = self.stretch(index)?;
        let from = self.keys[index];
        Some(Tip {
            seconds: from.at.as_secs_f64() + length * share,
            level: from.level + rise * from.easing.progress(share),
            speed: rise * from.easing.pace(share) / length,
        })
    }

    /// Кончик уса у ключа `index`. `None` — с этой стороны хода нет или значение держится.
    pub fn tip(&self, index: usize, side: Whisker) -> Option<Tip> {
        let segment = segment_of(index, side)?;
        let (length, rise) = self.stretch(segment)?;
        let from = self.keys[segment];
        let Easing::Curve(curve) = from.easing else {
            return None;
        };
        let (handle, way, spent) = match side {
            Whisker::Leaving => {
                let handle = curve.start;
                (handle, f64::from(handle.value()), f64::from(handle.time()))
            }
            Whisker::Arriving => {
                let handle = curve.finish;
                let (time, value) = (f64::from(handle.time()), f64::from(handle.value()));
                (handle, 1.0 - value, 1.0 - time)
            }
        };
        Some(Tip {
            seconds: from.at.as_secs_f64() + length * f64::from(handle.time()),
            level: from.level + rise * f64::from(handle.value()),
            speed: rise * way / (length * spent.max(SHORTEST)),
        })
    }

    /// Какую долю отрезка занимает плавность ключа `index` с одной стороны.
    pub fn reach(&self, index: usize, side: Whisker) -> Option<f64> {
        let (length, _) = self.stretch(segment_of(index, side)?)?;
        let tip = self.tip(index, side)?;
        let key = self.keys[index].at.as_secs_f64();
        Some((tip.seconds - key).abs() / length)
    }

    /// Куда вести ус, чтобы плавность заняла долю `reach`, а скорость у ключа осталась прежней.
    pub fn with_reach(&self, index: usize, side: Whisker, reach: f64) -> Option<Pull> {
        let (length, _) = self.stretch(segment_of(index, side)?)?;
        let speed = self.tip(index, side)?.speed;
        let key = self.keys[index].at.as_secs_f64();
        let seconds = match side {
            Whisker::Leaving => key + length * reach,
            Whisker::Arriving => key - length * reach,
        };
        Some(Pull::ToSpeed { seconds, speed })
    }

    /// Одна ли скорость по обе стороны ключа.
    pub fn is_smooth_at(&self, index: usize) -> bool {
        let speeds = Whisker::BOTH.map(|side| self.tip(index, side).map(|tip| tip.speed));
        let [Some(arriving), Some(leaving)] = speeds else {
            return false;
        };
        (arriving - leaving).abs() <= SMOOTH * arriving.abs().max(leaving.abs())
    }

    /// Новые ходы, если ус ключа `index` ведут в `pull`: ключ, от которого ход идёт, и сам ход.
    pub fn pulled(
        &self,
        index: usize,
        side: Whisker,
        pull: Pull,
        other: OtherHandle,
    ) -> Vec<(Time, Easing)> {
        let Some((at, easing, speed)) = self.pulled_one(index, side, pull) else {
            return Vec::new();
        };
        let mut changed = vec![(at, easing)];
        let opposite = side.other();
        if other == OtherHandle::Follows
            && let Some(tip) = self.tip(index, opposite)
        {
            let seconds = tip.seconds;
            let pull = Pull::ToSpeed { seconds, speed };
            let one = self.pulled_one(index, opposite, pull);
            changed.extend(one.map(|(at, easing, _)| (at, easing)));
        }
        changed
    }

    fn pulled_one(&self, index: usize, side: Whisker, pull: Pull) -> Option<(Time, Easing, f64)> {
        let segment = segment_of(index, side)?;
        let (length, rise) = self.stretch(segment)?;
        let from = self.keys[segment];
        let curve = match from.easing {
            Easing::Curve(curve) => curve,
            // У скачка и пружины усов нет: взятый ус делает из них ровный ход.
            Easing::Hold | Easing::Spring(_) => Curve::STRAIGHT,
        };
        let start = from.at.as_secs_f64();
        let seconds = match pull {
            Pull::ToLevel { seconds, .. } | Pull::ToSpeed { seconds, .. } => seconds,
        };
        let time = ((seconds - start) / length).clamp(0.0, 1.0);
        let spent = match side {
            Whisker::Leaving => time,
            Whisker::Arriving => 1.0 - time,
        }
        .max(SHORTEST);
        let way = match pull {
            // Между равными ключами подниматься некуда: у уса остаётся одна длина.
            _ if rise == 0.0 => spent,
            Pull::ToLevel { level, .. } => {
                let share = (level - from.level) / rise;
                match side {
                    Whisker::Leaving => share,
                    Whisker::Arriving => 1.0 - share,
                }
            }
            Pull::ToSpeed { speed, .. } => speed * length * spent / rise,
        };
        let value = match side {
            Whisker::Leaving => way,
            Whisker::Arriving => 1.0 - way,
        };
        let handle = CurveHandle::new(time as f32, value as f32)?;
        let curve = match side {
            Whisker::Leaving => Curve {
                start: handle,
                ..curve
            },
            Whisker::Arriving => Curve {
                finish: handle,
                ..curve
            },
        };
        let speed = rise * way / (length * spent);
        Some((from.at, Easing::Curve(curve), speed))
    }
}

/// Какому отрезку принадлежит ус.
fn segment_of(index: usize, side: Whisker) -> Option<usize> {
    match side {
        Whisker::Leaving => Some(index),
        Whisker::Arriving => index.checked_sub(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::keyframe::{Bend, EasingPreset, Keyframe, KeyframeTrack, PathPoint};
    use crate::model::mask::MaskVector;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    fn numbers(keys: &[(f64, f32, EasingPreset)]) -> KeyframeTrack {
        let keys = keys.iter().map(|(at, value, easing)| Keyframe {
            at: seconds(*at),
            value: *value,
            easing: easing.easing(),
        });
        KeyframeTrack::from_keys(keys.collect()).unwrap()
    }

    fn graph() -> Graph {
        let linear = EasingPreset::Linear;
        let track = numbers(&[
            (0.0, 10.0, linear),
            (2.0, 50.0, linear),
            (4.0, 90.0, linear),
        ]);
        Graph::of(TrackRef::Numbers(&track))
    }

    /// Скорость — это наклон кривой: сверяется с самим ходом.
    #[test]
    fn the_speed_is_the_slope_of_the_curve() {
        for preset in EasingPreset::ALL {
            let track = numbers(&[(1.0, 0.0, preset), (3.0, 100.0, preset)]);
            let graph = Graph::of(TrackRef::Numbers(&track));
            for step in 1..20 {
                let share = f64::from(step) / 20.0;
                let near = |by: f64| graph.point(0, share + by).unwrap();
                let (before, after) = (near(-1e-4), near(1e-4));
                let slope = (after.level - before.level) / (after.seconds - before.seconds);
                let speed = near(0.0).speed;
                assert!(
                    (slope - speed).abs() < 0.5,
                    "{preset:?} {share}: {slope} {speed}"
                );
            }
        }
    }

    #[test]
    fn a_pulled_handle_stands_where_it_was_put() {
        let graph = graph();
        let pull = Pull::ToLevel {
            seconds: 1.2,
            level: 10.0,
        };
        let changed = graph.pulled(0, Whisker::Leaving, pull, OtherHandle::Stays);
        let track = numbers(&[
            (0.0, 10.0, EasingPreset::Linear),
            (2.0, 50.0, EasingPreset::Linear),
        ]);
        let mut track = track;
        track.set_easing(changed[0].0, changed[0].1).unwrap();
        let tip = Graph::of(TrackRef::Numbers(&track))
            .tip(0, Whisker::Leaving)
            .unwrap();
        assert!((tip.seconds - 1.2).abs() < 1e-5 && (tip.level - 10.0).abs() < 1e-5);
        assert!(tip.speed.abs() < 1e-6, "ус лежит — ключ отпускает плавно");
    }

    /// Плавный ключ остаётся плавным, пока второй ус не попросят оставить.
    #[test]
    fn the_other_handle_keeps_the_speed_through_the_key() {
        let mut track = numbers(&[
            (0.0, 0.0, EasingPreset::Linear),
            (2.0, 100.0, EasingPreset::Linear),
            (6.0, 300.0, EasingPreset::Linear),
        ]);
        let graph = Graph::of(TrackRef::Numbers(&track));
        assert!(graph.is_smooth_at(1));
        let pull = Pull::ToSpeed {
            seconds: 3.0,
            speed: 10.0,
        };
        let alone = graph.pulled(1, Whisker::Leaving, pull, OtherHandle::Stays);
        assert_eq!(alone.len(), 1);
        for (at, easing) in graph.pulled(1, Whisker::Leaving, pull, OtherHandle::Follows) {
            track.set_easing(at, easing).unwrap();
        }
        let graph = Graph::of(TrackRef::Numbers(&track));
        assert!(graph.is_smooth_at(1));
        let tip = graph.tip(1, Whisker::Arriving).unwrap();
        assert!((tip.speed - 10.0).abs() < 1e-3, "{tip:?}");
    }

    #[test]
    fn a_handle_between_equal_keys_only_changes_its_length() {
        let linear = EasingPreset::Linear;
        let track = numbers(&[(0.0, 7.0, linear), (1.0, 7.0, linear)]);
        let graph = Graph::of(TrackRef::Numbers(&track));
        let pull = Pull::ToLevel {
            seconds: 0.8,
            level: 900.0,
        };
        let changed = graph.pulled(0, Whisker::Leaving, pull, OtherHandle::Follows);
        let Easing::Curve(curve) = changed[0].1 else {
            panic!("ход стал скачком");
        };
        assert!((curve.start.time() - 0.8).abs() < 1e-6);
        assert!(curve.start.value().is_finite());
    }

    /// У места клипа вверх отложен пройденный путь: стоит — ровно, едет — растёт.
    #[test]
    fn a_place_is_shown_as_the_way_passed() {
        let point = |x: f32| PathPoint::new(MaskVector::new(x, 0.0), Bend::Corner);
        let keys = [(0.0, 0.0), (1.0, 300.0), (2.0, 300.0), (3.0, 100.0)];
        let keys = keys.map(|(at, x)| Keyframe {
            at: seconds(at),
            value: point(x),
            easing: Easing::default(),
        });
        let track = KeyframeTrack::from_keys(keys.to_vec()).unwrap();
        let graph = Graph::of(TrackRef::Path(&track));
        assert_eq!(graph.height(), Height::Distance);
        let levels: Vec<f64> = graph.keys().iter().map(|key| key.level.round()).collect();
        assert_eq!(levels, [0.0, 300.0, 300.0, 500.0]);
    }
}
