//! Движение предмета как одно целое: сдвиг, размер и поворот. Чистая арифметика без видеокарты.
use projection::Projection;

/// Перевод точки одного кадра в точку другого без искажения формы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Motion {
    /// Масштаб, умноженный на косинус и на синус поворота.
    along: f64,
    across: f64,
    shift: [f64; 2],
}

essence::essence! {
    struct Motion { along, across, shift }
}

/// Где точка была и где она теперь.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pair {
    pub(crate) before: [f64; 2],
    pub(crate) after: [f64; 2],
}

/// Общее движение большинства точек.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Agreement {
    pub(crate) motion: Motion,
    /// Номера точек, которые едут вместе.
    pub(crate) agreed: Vec<usize>,
}

/// Меньше точек поворот и размер надёжно не задают.
const LEAST_POINTS: usize = 6;
/// Сколько раз пробуем угадать движение по двум случайным точкам. Даже когда вместе едет лишь
/// пятая часть точек, хотя бы одна удачная пара за столько попыток почти наверняка найдётся.
const GUESSES: usize = 160;
/// Сколько раз уточняем ответ по всем согласным точкам.
const REFINEMENTS: usize = 4;

impl Motion {
    pub(crate) const STILL: Self = Self {
        along: 1.0,
        across: 0.0,
        shift: [0.0; 2],
    };

    pub(crate) const fn shift(by: [f64; 2]) -> Self {
        Self {
            shift: by,
            ..Self::STILL
        }
    }

    pub(crate) fn apply(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            self.along * x - self.across * y + self.shift[0],
            self.across * x + self.along * y + self.shift[1],
        ]
    }

    /// Поворот и масштаб без сдвига: так движутся стрелки, а не точки.
    pub(crate) fn turn(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [
            self.along * x - self.across * y,
            self.across * x + self.along * y,
        ]
    }

    /// Сначала это движение, затем `next`.
    pub(crate) fn then(&self, next: &Self) -> Self {
        let turned = next.turn([self.along, self.across]);
        Self {
            along: turned[0],
            across: turned[1],
            shift: next.apply(self.shift),
        }
    }

    /// Движение обратно. `None` — предмет сжался в точку.
    pub(crate) fn back(&self) -> Option<Self> {
        let square = self.along * self.along + self.across * self.across;
        if square <= f64::EPSILON {
            return None;
        }
        let turned = Self {
            along: self.along / square,
            across: -self.across / square,
            shift: [0.0; 2],
        };
        Some(Self {
            shift: turned.turn(self.shift).map(|part| -part),
            ..turned
        })
    }

    /// Такой же поворот, но размер в `growth` раз больше, а точка `from` приходит в `to`.
    pub(crate) fn carrying(&self, from: [f64; 2], to: [f64; 2], growth: f64) -> Self {
        let turned = Self {
            along: self.along * growth,
            across: self.across * growth,
            shift: [0.0; 2],
        };
        Self {
            shift: apart(turned.turn(from), to),
            ..turned
        }
    }

    pub(crate) fn scale(&self) -> f64 {
        self.along.hypot(self.across)
    }

    /// То же движение как перевод плоскости: без наклона к камере.
    pub(crate) const fn projection(&self) -> Projection {
        Projection::from_rows([
            [self.along, -self.across, self.shift[0]],
            [self.across, self.along, self.shift[1]],
            [0.0, 0.0, 1.0],
        ])
    }

    /// Поворот на `angle` радиан и рост в `scale` раз вокруг нуля, затем сдвиг.
    pub(crate) fn from_parts(scale: f64, angle: f64, shift: [f64; 2]) -> Self {
        Self {
            along: scale * angle.cos(),
            across: scale * angle.sin(),
            shift,
        }
    }

    /// Числа для записи в файл. Обратно их читает [`Self::from_numbers`].
    pub(crate) const fn numbers(&self) -> [f64; 4] {
        [self.along, self.across, self.shift[0], self.shift[1]]
    }

    pub(crate) const fn from_numbers([along, across, x, y]: [f64; 4]) -> Self {
        Self {
            along,
            across,
            shift: [x, y],
        }
    }

    /// Часть пути от этого движения к другому.
    pub(crate) fn towards(&self, other: &Self, share: f64) -> Self {
        let between = |from: f64, to: f64| from + (to - from) * share;
        Self {
            along: between(self.along, other.along),
            across: between(self.across, other.across),
            shift: [0, 1].map(|axis| between(self.shift[axis], other.shift[axis])),
        }
    }

    pub(crate) fn rotation_degrees(&self) -> f64 {
        self.across.atan2(self.along).to_degrees()
    }

    /// Точное движение, которое переводит две точки в две другие. `None` — точки слились.
    fn through(first: &Pair, second: &Pair) -> Option<Self> {
        let [x, y] = apart(first.before, second.before);
        let [u, v] = apart(first.after, second.after);
        let length = x * x + y * y;
        if length < 1.0 {
            return None;
        }
        let (along, across) = ((x * u + y * v) / length, (x * v - y * u) / length);
        let turned = Self {
            along,
            across,
            shift: [0.0; 2],
        }
        .turn(first.before);
        Some(Self {
            along,
            across,
            shift: apart(turned, first.after),
        })
    }

    /// Движение с наименьшей суммой квадратов промахов. У каждой точки свой вес.
    fn nearest(pairs: impl Iterator<Item = (Pair, f64)> + Clone) -> Option<Self> {
        let whole: f64 = pairs.clone().map(|(_, weight)| weight).sum();
        if pairs.clone().count() < 2 || whole <= 0.0 {
            return None;
        }
        let middle = |pick: fn(&Pair) -> [f64; 2]| {
            let sum = pairs.clone().fold([0.0; 2], |sum, (pair, weight)| {
                let point = pick(&pair);
                [sum[0] + point[0] * weight, sum[1] + point[1] * weight]
            });
            sum.map(|part| part / whole)
        };
        let (from, to) = (middle(|pair| pair.before), middle(|pair| pair.after));
        let (mut along, mut across, mut length) = (0.0, 0.0, 0.0);
        for (pair, weight) in pairs {
            let [x, y] = apart(from, pair.before);
            let [u, v] = apart(to, pair.after);
            along += (x * u + y * v) * weight;
            across += (x * v - y * u) * weight;
            length += (x * x + y * y) * weight;
        }
        // Все точки слились в одну: поворот по ним не узнать.
        if length / whole < 1e-3 {
            return None;
        }
        let turned = Self {
            along: along / length,
            across: across / length,
            shift: [0.0; 2],
        };
        Some(Self {
            shift: apart(turned.turn(from), to),
            ..turned
        })
    }

    fn miss(&self, pair: &Pair) -> f64 {
        let [x, y] = apart(self.apply(pair.before), pair.after);
        x.hypot(y)
    }
}

/// Стрелка от первой точки ко второй.
fn apart(from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    [to[0] - from[0], to[1] - from[1]]
}

/// Чьё движение ищут.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Whose<'a> {
    /// Предмета: он занимает почти всю область, где ищут точки.
    Object,
    /// Самой камеры. Прохожих перед ней может быть больше, чем фона, но прохожий занимает одно
    /// место, а фон виден по всему кадру.
    Camera {
        /// Насколько верить каждой точке: те, что раньше ехали сами по себе, весят меньше.
        trust: &'a [f64],
        /// Стороны кадра.
        size: [f64; 2],
    },
}

/// Меньше этой доли кадра точки занимать не могут: стена с одной картиной — тоже фон.
const LEAST_BREADTH: f64 = 0.15;

impl Whose<'_> {
    fn trust(self, number: usize) -> f64 {
        match self {
            Self::Object => 1.0,
            Self::Camera { trust, .. } => trust.get(number).copied().unwrap_or(1.0),
        }
    }

    /// Насколько широко по кадру разошлись согласные точки: единица — ровно по всему.
    fn breadth(self, spread: &Spread) -> f64 {
        let Self::Camera { size, .. } = self else {
            return 1.0;
        };
        // У точек, рассыпанных по отрезку ровно, разброс — двенадцатая часть квадрата длины.
        let share = |axis: usize| (spread.of(axis) * 12.0).sqrt() / size[axis];
        (share(0) * share(1)).sqrt().clamp(LEAST_BREADTH, 1.0)
    }
}

/// Разброс точек, у каждой из которых свой вес.
#[derive(Default)]
struct Spread {
    whole: f64,
    sum: [f64; 2],
    square: [f64; 2],
}

impl Spread {
    fn add(&mut self, point: [f64; 2], weight: f64) {
        self.whole += weight;
        for (axis, place) in point.into_iter().enumerate() {
            self.sum[axis] += place * weight;
            self.square[axis] += place * place * weight;
        }
    }

    fn of(&self, axis: usize) -> f64 {
        if self.whole <= 0.0 {
            return 0.0;
        }
        let middle = self.sum[axis] / self.whole;
        (self.square[axis] / self.whole - middle * middle).max(0.0)
    }
}

/// Находит движение, с которым согласно больше всего точек: остальные — фон, блики и ошибки.
/// `tolerance` — на сколько пикселей согласная точка вправе промахнуться. Ответ для одних и тех же
/// точек всегда один и тот же, иначе повторный трекинг давал бы другой путь.
pub(crate) fn agree(
    pairs: &[Pair],
    expected: &Motion,
    tolerance: f64,
    whose: Whose<'_>,
) -> Option<Agreement> {
    if pairs.len() < LEAST_POINTS {
        return None;
    }
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let guesses = (0..GUESSES).filter_map(|_| {
        let first = dice.below(pairs.len());
        let second = dice.below(pairs.len());
        Motion::through(&pairs[first], &pairs[second])
    });
    // Меру берём мягкой: внутри допуска близкая точка весит больше дальней.
    let weight = |motion: &Motion, number: usize| -> f64 {
        let share = motion.miss(&pairs[number]) / tolerance;
        (1.0 - share * share).max(0.0) * whose.trust(number)
    };
    let support = |motion: &Motion| -> f64 {
        let mut spread = Spread::default();
        for (number, pair) in pairs.iter().enumerate() {
            spread.add(pair.after, weight(motion, number));
        }
        spread.whole * whose.breadth(&spread)
    };
    let mut best = (support(expected), *expected);
    for guess in guesses {
        let score = support(&guess);
        if score > best.0 {
            best = (score, guess);
        }
    }
    let mut motion = best.1;
    let agreed_with = |motion: &Motion| -> Vec<usize> {
        let numbered = pairs.iter().enumerate();
        numbered
            .filter(|(_, pair)| motion.miss(pair) < tolerance)
            .map(|(number, _)| number)
            .collect()
    };
    let mut agreed = agreed_with(&motion);
    for _ in 0..REFINEMENTS {
        if agreed.len() < LEAST_POINTS {
            return None;
        }
        let near = agreed.iter().map(|number| {
            let share = match whose {
                Whose::Object => 1.0,
                // Медленный прохожий ещё в допуске, но чем он дальше, тем меньше тянет за собой.
                Whose::Camera { .. } => weight(&motion, *number).powi(2),
            };
            (pairs[*number], share)
        });
        motion = Motion::nearest(near)?;
        agreed = agreed_with(&motion);
    }
    (agreed.len() >= LEAST_POINTS).then_some(Agreement { motion, agreed })
}

/// Повторяемая случайность: xorshift.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn turned(scale: f64, degrees: f64, shift: [f64; 2]) -> Motion {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Motion {
            along: scale * cos,
            across: scale * sin,
            shift,
        }
    }

    fn cloud(count: usize) -> Vec<[f64; 2]> {
        let mut dice = Dice(77);
        (0..count)
            .map(|_| [300.0, 200.0].map(|side| dice.below(1000) as f64 * side / 1000.0 + 50.0))
            .collect()
    }

    #[test]
    fn motions_add_up_in_order() {
        let first = turned(1.5, 20.0, [10.0, -4.0]);
        let second = turned(0.8, -50.0, [3.0, 9.0]);
        let both = first.then(&second);
        let point = [12.0, 34.0];
        let one_by_one = second.apply(first.apply(point));
        for (whole, part) in both.apply(point).into_iter().zip(one_by_one) {
            assert!((whole - part).abs() < 1e-9);
        }
        let home = both.back().unwrap().apply(both.apply(point));
        assert!((home[0] - point[0]).abs() < 1e-9 && (home[1] - point[1]).abs() < 1e-9);
        assert!((both.scale() - 1.2).abs() < 1e-9);
        assert!((both.rotation_degrees() + 30.0).abs() < 1e-9);
    }

    #[test]
    fn majority_is_found_among_a_moving_background() {
        let object = turned(1.05, 4.0, [14.0, -6.0]);
        let background = Motion::shift([-9.0, 2.0]);
        let pairs: Vec<Pair> = cloud(100)
            .into_iter()
            .enumerate()
            .map(|(number, before)| {
                let motion = if number % 5 < 3 { object } else { background };
                Pair {
                    before,
                    after: motion.apply(before),
                }
            })
            .collect();
        let found = agree(&pairs, &Motion::STILL, 1.5, Whose::Object).unwrap();
        assert!((found.motion.scale() - 1.05).abs() < 1e-3);
        assert!((found.motion.rotation_degrees() - 4.0).abs() < 0.05);
        assert!((58..=66).contains(&found.agreed.len()), "{found:?}");
        assert_eq!(
            agree(&pairs, &Motion::STILL, 1.5, Whose::Object).unwrap(),
            found,
            "повтор даёт то же"
        );
    }

    #[test]
    fn a_handful_of_points_is_not_an_answer() {
        let pairs: Vec<Pair> = cloud(5)
            .into_iter()
            .map(|point| Pair {
                before: point,
                after: point,
            })
            .collect();
        assert_eq!(agree(&pairs, &Motion::STILL, 1.5, Whose::Object), None);
        // Точек много, но каждая сама по себе.
        let mut dice = Dice(5);
        let scattered: Vec<Pair> = cloud(40)
            .into_iter()
            .map(|before| Pair {
                before,
                after: [dice.below(900) as f64, dice.below(900) as f64],
            })
            .collect();
        let found = agree(&scattered, &Motion::STILL, 1.5, Whose::Object);
        assert!(found.is_none_or(|found| found.agreed.len() < 9));
    }
}
