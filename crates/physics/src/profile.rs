//! Облик формы десятком чисел: по нему узнают ту же форму, обведённую другой видеокартой.
//!
//! Одна и та же картинка на двух видеокартах обводится чуть по-разному: прозрачность края у них округляется не одинаково. Поэтому сами контуры не сравнишь, а облик скажет, насколько далеко
//! разошлись края.
use crate::form::Form;

/// Сторон, с которых меряют, докуда форма достаёт.
const SIDES: usize = 16;

/// Облик одной формы.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Profile {
    /// Как далеко форма тянется в каждую из сторон, от середины.
    reach: [f32; SIDES],
    area: f32,
    /// Как она вытянута: по этому отличают полоску лёжа от полоски стоя, даже если они достают одинаково далеко.
    spread: [f32; 3],
    /// Длина края.
    edge: f32,
    /// Где середина стоит на самом предмете.
    middle: [f32; 2],
}

impl Profile {
    /// Столько чисел занимает облик в файле.
    pub const LENGTH: usize = SIDES + 7;

    fn of(points: impl Iterator<Item = [f32; 2]> + Clone, middle: [f32; 2]) -> Self {
        let mut reach = [0.0; SIDES];
        for (side, far) in reach.iter_mut().enumerate() {
            let (sin, cos) = (std::f32::consts::TAU * side as f32 / SIDES as f32).sin_cos();
            let along = points.clone().map(|[x, y]| x.mul_add(cos, y * sin));
            *far = along.fold(0.0, f32::max);
        }
        Self {
            reach,
            middle,
            ..Self::default()
        }
    }

    /// Облик россыпи точек: у того, что гнётся, вместо контура узелки.
    pub fn of_points(points: &[[f32; 2]]) -> Self {
        let count = points.len().max(1) as f32;
        let sum = points
            .iter()
            .fold([0.0; 2], |[a, b], [x, y]| [a + x, b + y]);
        let middle = sum.map(|own: f32| own / count);
        let own = points.iter().map(|[x, y]| [x - middle[0], y - middle[1]]);
        let mut spread = [0.0; 3];
        for [x, y] in own.clone() {
            for (sum, part) in spread.iter_mut().zip([x * x, y * y, x * y]) {
                *sum += part / count;
            }
        }
        Self {
            spread,
            ..Self::of(own, middle)
        }
    }

    /// Такая же форма, но середина у неё на предмете вот здесь.
    #[must_use]
    pub const fn standing_at(self, middle: [f32; 2]) -> Self {
        Self { middle, ..self }
    }

    pub fn numbers(&self) -> [f32; Self::LENGTH] {
        let mut numbers = [0.0; Self::LENGTH];
        let own = self.reach.iter().chain(&self.spread).chain(&self.middle);
        let own = own.chain([&self.area, &self.edge]);
        numbers
            .iter_mut()
            .zip(own)
            .for_each(|(to, from)| *to = *from);
        numbers
    }

    pub fn from_numbers(numbers: [f32; Self::LENGTH]) -> Self {
        let mut own = Self::default();
        let mut left = numbers.into_iter();
        let places = own.reach.iter_mut().chain(&mut own.spread);
        let places = places.chain(&mut own.middle);
        for place in places.chain([&mut own.area, &mut own.edge]) {
            *place = left.next().unwrap_or_default();
        }
        own
    }

    /// Где середина стоит на самом предмете.
    pub const fn middle(&self) -> [f32; 2] {
        self.middle
    }

    /// Самое дальнее, докуда форма достаёт.
    pub fn size(&self) -> f32 {
        self.reach.iter().copied().fold(0.0, f32::max)
    }

    /// Насколько разошлись края, в долях величины предмета. Ноль — форма та же самая.
    pub fn distance(&self, other: &Self) -> f32 {
        let size = self.size().max(other.size());
        // Точка на точку: сравнивать нечего.
        if size <= f32::MIN_POSITIVE {
            return 0.0;
        }
        let pairs = self.reach.iter().chain(&self.middle);
        let pairs = pairs.zip(other.reach.iter().chain(&other.middle));
        let shift = pairs.map(|(one, other)| (one - other).abs() / size);
        // Край, сдвинутый везде на δ, меняет площадь на δ·край, а вытянутость — самое большее на δ·край·величина².
        let edge = self.edge.max(other.edge).max(size);
        let area = (self.area - other.area).abs() / (edge * size);
        let turns = self.spread.iter().zip(&other.spread);
        let weight = if self.edge > 0.0 { edge * size } else { size };
        let turns = turns.map(|(one, other)| (one - other).abs() / (weight * size * size));
        // А край он меняет на δ·2π. По краю же видно и дырку, слишком мелкую для площади.
        let edges = (self.edge - other.edge).abs() / (std::f32::consts::TAU * size);
        let mut all = shift.chain([area, edges]).chain(turns);
        // Испорченное число похожим не бывает, а `max` его пропустил бы.
        all.try_fold(0.0, |far: f32, own| own.is_finite().then(|| far.max(own)))
            .unwrap_or(f32::INFINITY)
    }
}

impl Form {
    /// Облик этой формы. Отсчитан от её центра тяжести.
    pub fn profile(&self) -> Profile {
        let ends = self.segments.iter().map(|[x, y, ..]| [*x, *y]);
        let mut spread = [0.0; 3];
        let mut edge = 0.0;
        for [ax, ay, bx, by] in &self.segments {
            edge += (bx - ax).hypot(by - ay);
            // Вклад треугольника от начала координат: сумма по краю даёт интеграл по площади.
            let cross = ax * by - bx * ay;
            let parts = [
                ax * ax + ax * bx + bx * bx,
                ay * ay + ay * by + by * by,
                ax * ay + bx * by + (ax * by + bx * ay) / 2.0,
            ];
            for (sum, part) in spread.iter_mut().zip(parts) {
                *sum += cross * part / 12.0;
            }
        }
        Profile {
            area: self.area,
            spread,
            edge,
            ..Profile::of(ends, self.middle())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Outline;

    fn form(rings: &[&[[f32; 2]]]) -> Form {
        let rings = rings.iter().map(|ring| ring.to_vec()).collect();
        Form::new(&Outline::Rings(rings)).unwrap()
    }

    fn block([x, y]: [f32; 2], [width, height]: [f32; 2]) -> Vec<[f32; 2]> {
        vec![
            [x, y],
            [x + width, y],
            [x + width, y + height],
            [x, y + height],
        ]
    }

    /// Дрогнувший край — та же форма, а любое заметное отличие — другая, даже если площадь, размах и середина совпали.
    #[test]
    fn only_a_visible_change_makes_another_form() {
        let square = form(&[&block([-1.0, -1.0], [2.0, 2.0])]).profile();
        let shaken = form(&[&block([-1.002, -0.999], [2.001, 2.002])]).profile();
        assert!(square.distance(&shaken) < 0.004);
        assert_eq!(square.distance(&square), 0.0);

        let lying = form(&[&block([-1.0, -0.2], [2.0, 0.4])]).profile();
        let standing = form(&[&block([-0.2, -1.0], [0.4, 2.0])]).profile();
        let moved = form(&[&block([-0.9, -1.0], [2.0, 2.0])]).profile();
        // Треугольник и он же вниз головой: вытянуты они одинаково.
        let up = form(&[&[[0.0, -1.0], [0.866, 0.5], [-0.866, 0.5]]]).profile();
        let down = form(&[&[[0.0, 1.0], [-0.866, -0.5], [0.866, -0.5]]]).profile();
        let hollow = form(&[
            &block([-1.0, -1.0], [2.0, 2.0]),
            &block([-0.1, -0.1], [0.2, 0.2]),
        ])
        .profile();
        for (one, other) in [
            (lying, standing),
            (square, moved),
            (up, down),
            (square, hollow),
        ] {
            assert!(one.distance(&other) > 0.015, "{one:?} и {other:?}");
        }
    }

    /// В файле облик лежит числами и возвращается тем же, а испорченное число похожим не считается.
    #[test]
    fn a_profile_survives_the_file() {
        let own = form(&[&block([-1.0, -0.5], [3.0, 1.0])]).profile();
        let mut numbers = own.numbers();
        assert_eq!(Profile::from_numbers(numbers), own);
        numbers[3] = f32::NAN;
        assert!(own.distance(&Profile::from_numbers(numbers)) > 1.0);
        let knots = Profile::of_points(&[[0.0, 0.0], [4.0, 0.0], [4.0, 2.0]]);
        let other = Profile::of_points(&[[0.0, 0.0], [4.0, 0.0], [4.0, 3.0]]);
        assert_eq!(knots.distance(&knots), 0.0);
        assert!(knots.distance(&other) > 0.05);
    }
}
