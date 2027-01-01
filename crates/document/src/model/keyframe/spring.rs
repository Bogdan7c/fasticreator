//! Пружина: значение перелетает цель, качается и успокаивается точно к следующему ключу.
//!
//! У неё одна ручка — отскок. Частота считается из него: чем сильнее отскок, тем чаще надо
//! качаться, чтобы успеть успокоиться за тот же отрезок.
use std::f64::consts::PI;

/// Во сколько раз к концу отрезка стихают колебания: остаток глазу уже не виден.
const SETTLED: f64 = 200.0;

/// Ход пружины или кусок этого хода, который остался после разреза клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    /// На какую долю пути первый перелёт заходит за цель.
    bounce: f32,
    /// Какая часть всего хода досталась отрезку. У целой пружины — от 0 до 1, у пущенной назад
    /// начало больше конца.
    from: f32,
    to: f32,
}

essence::essence! {
    struct Spring { bounce, from, to }
}

impl Spring {
    /// Слабее отскока не видно, а сильнее — это уже дребезг.
    pub const BOUNCE: std::ops::RangeInclusive<f32> = 0.05..=0.8;
    pub const USUAL: Self = Self::whole(0.4);

    const fn whole(bounce: f32) -> Self {
        Self {
            bounce,
            from: 0.0,
            to: 1.0,
        }
    }

    /// Отскок прижимается к пределам. `None` — не число.
    pub fn new(bounce: f32) -> Option<Self> {
        let clamped = bounce.clamp(*Self::BOUNCE.start(), *Self::BOUNCE.end());
        bounce.is_finite().then(|| Self::whole(clamped))
    }

    /// Кусок пружины из файла. `None` — не числа или кусок без длины.
    pub fn piece(bounce: f32, from: f32, to: f32) -> Option<Self> {
        let is_inside = |share: f32| (0.0..=1.0).contains(&share);
        let whole = Self::new(bounce)?;
        (is_inside(from) && is_inside(to) && from != to).then_some(Self { from, to, ..whole })
    }

    pub const fn bounce(self) -> f32 {
        self.bounce
    }

    pub const fn part(self) -> (f32, f32) {
        (self.from, self.to)
    }

    pub fn is_whole(self) -> bool {
        self == Self::whole(self.bounce)
    }

    /// Когда целая пружина дальше всего за целью.
    pub fn peak(self) -> f64 {
        PI / self.rates().1
    }

    /// Затухание и частота на весь ход.
    fn rates(self) -> (f64, f64) {
        let fading = SETTLED.ln();
        let frequency = PI * fading / (1.0 / f64::from(self.bounce)).ln();
        (fading, frequency)
    }

    /// Путь целой пружины к доле времени `time`, без поправки на остаток колебаний.
    fn way(self, time: f64) -> f64 {
        let (fading, frequency) = self.rates();
        let turn = frequency * time;
        1.0 - (-fading * time).exp() * (turn.cos() + fading / frequency * turn.sin())
    }

    fn moment(self, time: f64) -> f64 {
        f64::from(self.from) + (f64::from(self.to) - f64::from(self.from)) * time
    }

    /// Откуда и на сколько поднимается кусок. `None` — он вернулся туда, откуда вышел.
    fn rise(self) -> Option<(f64, f64)> {
        let start = self.way(self.moment(0.0));
        let rise = self.way(self.moment(1.0)) - start;
        (rise.abs() > 1e-9).then_some((start, rise))
    }

    pub(super) fn progress(self, time: f64) -> f64 {
        // Концы точные: у ключа стоит ровно его значение.
        if time <= 0.0 || time >= 1.0 {
            return time.clamp(0.0, 1.0);
        }
        self.rise().map_or(time, |(start, rise)| {
            (self.way(self.moment(time)) - start) / rise
        })
    }

    /// Во сколько раз быстрее ровного хода.
    pub(super) fn pace(self, time: f64) -> f64 {
        let (fading, frequency) = self.rates();
        let at = self.moment(time);
        let slope = (-fading * at).exp() * (fading * fading + frequency * frequency) / frequency
            * (frequency * at).sin();
        let length = f64::from(self.to) - f64::from(self.from);
        self.rise().map_or(1.0, |(_, rise)| slope * length / rise)
    }

    pub(super) fn split(self, time: f64) -> (Self, Self) {
        let middle = self.moment(time) as f32;
        let before = Self { to: middle, ..self };
        let after = Self {
            from: middle,
            ..self
        };
        (before, after)
    }

    pub(super) fn reversed(self) -> Self {
        Self {
            from: self.to,
            to: self.from,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_goes_past_the_goal_as_far_as_asked_and_settles() {
        for bounce in [0.05, 0.2, 0.4, 0.8] {
            let spring = Spring::new(bounce).unwrap();
            let peak = (0..=2000).map(|step| spring.progress(f64::from(step) / 2000.0));
            let peak = peak.fold(0.0, f64::max);
            assert!(
                (peak - 1.0 - f64::from(bounce)).abs() < 0.02,
                "{bounce}: {peak}"
            );
            assert_eq!((spring.progress(0.0), spring.progress(1.0)), (0.0, 1.0));
            assert!(
                (spring.progress(0.98) - 1.0).abs() < 0.02,
                "к концу успокоилась"
            );
        }
    }

    /// Разрезанная и пущенная назад пружина идёт там же, где целая.
    #[test]
    fn pieces_of_a_spring_repeat_it() {
        let whole = Spring::USUAL;
        for cut in [0.13, 0.4, 0.77] {
            let (before, after) = whole.split(cut);
            let middle = whole.progress(cut);
            for step in 0..=20 {
                let share = f64::from(step) / 20.0;
                let left = before.progress(share) * middle;
                assert!((left - whole.progress(cut * share)).abs() < 1e-4);
                let right = middle + after.progress(share) * (1.0 - middle);
                let expected = whole.progress(cut + (1.0 - cut) * share);
                assert!((right - expected).abs() < 1e-4, "{cut} {share}");
                let back = 1.0 - whole.reversed().progress(share);
                assert!((back - whole.progress(1.0 - share)).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn nonsense_from_a_file_is_refused() {
        assert_eq!(Spring::new(f32::NAN), None);
        assert_eq!(Spring::new(9.0).unwrap().bounce(), 0.8);
        assert_eq!(Spring::piece(0.4, 0.5, 0.5), None);
        assert_eq!(Spring::piece(0.4, 0.5, 7.0), None);
    }
}
