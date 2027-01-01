//! Таблица цвета (LUT): какой цвет поставить вместо пришедшего.
//!
//! В таблице бывает две ступени: кривая для каждого канала и куб, где цвет ищут по всем трём
//! каналам сразу. Есть хотя бы одна из них, а если обе — кривая идёт первой.
mod cube_file;
mod name;

pub use cube_file::LutError;
pub use name::LogInName;

use crate::{Profile, Rgb};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Отрезок входного сигнала, который ступень раскладывает по своим точкам. Всё за его краями
/// получает цвет края.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Domain {
    pub low: [f32; 3],
    pub high: [f32; 3],
}

essence::essence! {
    struct Domain { low, high }
}

impl Domain {
    pub const UNIT: Self = Self {
        low: [0.0; 3],
        high: [1.0; 3],
    };

    /// Все границы — числа, и верхняя выше нижней.
    fn is_valid(&self) -> bool {
        let mut edges = self.low.iter().zip(&self.high);
        edges.all(|(low, high)| low.is_finite() && high.is_finite() && low < high)
    }

    /// Место сигнала на отрезке: от 0 до 1.
    pub fn place(&self, color: Rgb) -> Rgb {
        std::array::from_fn(|channel| {
            let (low, high) = (f64::from(self.low[channel]), f64::from(self.high[channel]));
            ((color[channel] - low) / (high - low)).clamp(0.0, 1.0)
        })
    }
}

/// Одна ступень таблицы.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    /// Число точек по одной оси.
    side: u32,
    domain: Domain,
    colors: Vec<[f32; 3]>,
}

impl essence::Essence for Stage {
    fn tell(&self, words: &mut essence::Words<'_>) {
        let Self {
            side,
            domain,
            colors,
        } = self;
        words.open();
        words.field("side", side);
        words.field("domain", domain);
        words.close();
        // Точек бывают десятки тысяч: байтами короче.
        let shares = colors.iter().flatten();
        words.bytes(shares.flat_map(|share| share.to_le_bytes()));
    }
}

impl Stage {
    pub const fn side(&self) -> u32 {
        self.side
    }

    pub const fn domain(&self) -> Domain {
        self.domain
    }

    /// Точки кривой по порядку, а у куба быстрее всего меняется красный, затем зелёный.
    pub fn colors(&self) -> &[[f32; 3]] {
        &self.colors
    }

    fn color(&self, index: usize) -> Rgb {
        self.colors[index].map(f64::from)
    }
}

/// Стороны куба: меньше двух точек нет смысла, больше 65 производители не выпускают.
const CUBE_SIDES: std::ops::RangeInclusive<u32> = 2..=65;
/// Длина кривой; верхний предел — из описания формата.
const CURVE_POINTS: std::ops::RangeInclusive<u32> = 2..=65_536;

/// Таблица целиком. После создания не меняется, поэтому сравнивается по отпечатку.
#[derive(Clone, Debug)]
pub struct Lut {
    name: String,
    curve: Option<Stage>,
    cube: Option<Stage>,
    print: u64,
}

essence::essence! {
    struct Lut { curve, cube }
    apart {
        name: "подпись человека",
        print: "следует из чисел",
    }
}

impl PartialEq for Lut {
    fn eq(&self, other: &Self) -> bool {
        self.print == other.print
    }
}

impl Eq for Lut {}

/// Числа таблицы без проверки: из файла .cube или из проекта.
#[derive(Clone, Debug, PartialEq)]
pub struct RawStage {
    pub side: u32,
    pub domain: Domain,
    pub colors: Vec<[f32; 3]>,
}

impl Lut {
    /// Разбирает текст файла .cube.
    pub fn from_cube_file(name: String, text: &str) -> Result<Self, LutError> {
        let (curve, cube) = cube_file::parse(text)?;
        Self::new(name, curve, cube)
    }

    /// Проверяет числа и собирает таблицу.
    pub fn new(
        name: String,
        curve: Option<RawStage>,
        cube: Option<RawStage>,
    ) -> Result<Self, LutError> {
        if curve.is_none() && cube.is_none() {
            return Err(LutError::NoTable);
        }
        let curve = curve
            .map(|raw| checked(raw, &CURVE_POINTS, |side| side))
            .transpose()?;
        let cube = cube
            .map(|raw| checked(raw, &CUBE_SIDES, |side| side.pow(3)))
            .transpose()?;
        let mut hasher = DefaultHasher::new();
        name.hash(&mut hasher);
        for stage in [&curve, &cube] {
            let Some(stage) = stage else {
                0u32.hash(&mut hasher);
                continue;
            };
            stage.side.hash(&mut hasher);
            let edges = [stage.domain.low, stage.domain.high];
            for numbers in edges.iter().chain(&stage.colors) {
                numbers.map(f32::to_bits).hash(&mut hasher);
            }
        }
        Ok(Self {
            name,
            curve,
            cube,
            print: hasher.finish(),
        })
    }

    /// Имя файла без расширения.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn curve(&self) -> Option<&Stage> {
        self.curve.as_ref()
    }

    pub const fn cube(&self) -> Option<&Stage> {
        self.cube.as_ref()
    }

    /// Отпечаток имени и чисел: у равных таблиц он один.
    pub const fn print(&self) -> u64 {
        self.print
    }

    /// Какой Log таблица, судя по имени, проявляет сама.
    pub fn expected_log(&self) -> Option<LogInName> {
        name::log_in(&self.name)
    }

    /// Цвет таблицы для сигнала. Это эталон: рендер считает то же самое на видеокарте.
    pub fn apply(&self, signal: Rgb) -> Rgb {
        let bent = match &self.curve {
            Some(curve) => along_curve(curve, signal),
            None => signal,
        };
        match &self.cube {
            Some(cube) => inside_cube(cube, bent),
            None => bent,
        }
    }
}

/// Что получает таблица на вход.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LutInput {
    /// Картинка такая, какой её видно на экране.
    #[default]
    Screen,
    /// Свет клипа, снова упакованный в Log камеры: для таблиц, которые проявляют сами.
    Log(Profile),
}

essence::essence! {
    enum LutInput { Screen, Log(part) }
}

fn checked(
    raw: RawStage,
    sides: &std::ops::RangeInclusive<u32>,
    count: impl Fn(u32) -> u32,
) -> Result<Stage, LutError> {
    let RawStage {
        side,
        domain,
        colors,
    } = raw;
    if !sides.contains(&side) {
        return Err(LutError::WrongSize(side));
    }
    let expected = count(side) as usize;
    if colors.len() != expected {
        return Err(LutError::WrongCount {
            expected,
            found: colors.len(),
        });
    }
    if !domain.is_valid() {
        return Err(LutError::WrongRange);
    }
    if colors.iter().flatten().any(|number| !number.is_finite()) {
        return Err(LutError::NotFinite);
    }
    Ok(Stage {
        side,
        domain,
        colors,
    })
}

fn along_curve(curve: &Stage, signal: Rgb) -> Rgb {
    let last = f64::from(curve.side - 1);
    let places = curve.domain.place(signal);
    std::array::from_fn(|channel| {
        let place = places[channel] * last;
        let start = place.floor().min(last - 1.0);
        let [from, to] = [start, start + 1.0].map(|index| curve.color(index as usize)[channel]);
        from + (to - from) * (place - start)
    })
}

/// Цвет между восемью ближайшими точками. Кубик делится на шесть пирамид вокруг серой
/// диагонали, поэтому серое остаётся серым: при обычном смешении всех восьми точек оно
/// получает оттенок соседних цветов.
fn inside_cube(cube: &Stage, signal: Rgb) -> Rgb {
    let last = f64::from(cube.side - 1);
    let place = cube.domain.place(signal).map(|place| place * last);
    let corner = place.map(|place| place.floor().min(last - 1.0));
    let rest: Rgb = std::array::from_fn(|channel| place[channel] - corner[channel]);
    let side = cube.side as usize;
    let at = |step: [usize; 3]| {
        let [red, green, blue] =
            std::array::from_fn(|channel| corner[channel] as usize + step[channel]);
        cube.color(red + side * (green + side * blue))
    };
    // Идём от угла к углу: сначала по оси, где остаток больше всего, в конце — где меньше.
    let mut axes = [0, 1, 2];
    axes.sort_by(|a: &usize, b| rest[*b].total_cmp(&rest[*a]));
    let mut step = [0; 3];
    let mut color = at(step);
    for axis in axes {
        let before = at(step);
        step[axis] = 1;
        let after = at(step);
        for channel in 0..3 {
            color[channel] += (after[channel] - before[channel]) * rest[axis];
        }
    }
    color
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(side: u32, domain: Domain, color: impl Fn(Rgb) -> Rgb) -> RawStage {
        let place = |index: u32| {
            std::array::from_fn(|channel| {
                let (low, high) = (
                    f64::from(domain.low[channel]),
                    f64::from(domain.high[channel]),
                );
                let step = index / side.pow(channel as u32) % side;
                low + (high - low) * f64::from(step) / f64::from(side - 1)
            })
        };
        let colors = (0..side.pow(3)).map(|index| color(place(index)).map(|n| n as f32));
        RawStage {
            side,
            domain,
            colors: colors.collect(),
        }
    }

    fn near(actual: Rgb, expected: Rgb) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 1e-6,
                "{actual} вместо {expected}"
            );
        }
    }

    /// Линейную таблицу оба вида ступеней повторяют точно, где бы ни лежал её отрезок.
    #[test]
    fn both_stages_follow_their_domain() {
        let domain = Domain {
            low: [-0.5, 0.0, 0.25],
            high: [1.5, 2.0, 0.75],
        };
        let mix = |[red, green, blue]: Rgb| [green, blue, 0.5 * red + 0.1];
        let cube = Lut::new("a".into(), None, Some(raw(5, domain, mix))).unwrap();
        for color in [[0.3, 1.2, 0.4], [-0.5, 0.0, 0.25], [1.5, 2.0, 0.75]] {
            near(cube.apply(color), mix(color));
        }
        // За краем отрезка держится цвет края.
        near(cube.apply([9.0, -9.0, 9.0]), mix([1.5, 0.0, 0.75]));

        let curve = RawStage {
            side: 3,
            domain,
            colors: vec![[0.0, 0.0, 0.0], [0.5, 0.1, 1.0], [1.0, 1.0, 0.0]],
        };
        let curve = Lut::new("b".into(), Some(curve), None).unwrap();
        near(curve.apply([0.0, 1.5, 0.625]), [0.25, 0.55, 0.5]);
    }

    /// Кривая стоит перед кубом, и куб видит уже её ответ.
    #[test]
    fn the_curve_comes_before_the_cube() {
        let curve = RawStage {
            side: 2,
            domain: Domain::UNIT,
            colors: vec![[0.0; 3], [2.0; 3]],
        };
        let domain = Domain {
            low: [0.0; 3],
            high: [2.0; 3],
        };
        let cube = raw(3, domain, |color| color.map(|number| 1.0 - number / 2.0));
        let lut = Lut::new("both".into(), Some(curve), Some(cube)).unwrap();
        near(lut.apply([0.25, 0.5, 1.0]), [0.75, 0.5, 0.0]);
    }

    /// Серая ось таблицы серая — серым остаётся и всё между её точками.
    #[test]
    fn gray_between_the_points_stays_gray() {
        let bent = |color: Rgb| {
            let [red, green, blue] = color;
            let gray = red == green && green == blue;
            if gray {
                color.map(|n| n * n)
            } else {
                [1.0, 0.0, 0.5]
            }
        };
        let lut = Lut::new("g".into(), None, Some(raw(4, Domain::UNIT, bent))).unwrap();
        for step in 0..=50 {
            let [red, green, blue] = lut.apply([f64::from(step) / 50.0; 3]);
            assert!((red - green).abs() < 1e-9 && (green - blue).abs() < 1e-9);
        }
    }

    #[test]
    fn equal_tables_are_equal_and_broken_ones_are_refused() {
        let stage = || raw(2, Domain::UNIT, |color| color);
        let lut = |name: &str| Lut::new(name.into(), None, Some(stage())).unwrap();
        assert_eq!(lut("a"), lut("a"));
        assert_ne!(lut("a"), lut("b"), "имя видно пользователю");
        let mut other = stage();
        other.colors[3][1] = 0.5;
        assert_ne!(lut("a"), Lut::new("a".into(), None, Some(other)).unwrap());

        let refused = |change: fn(&mut RawStage)| {
            let mut stage = stage();
            change(&mut stage);
            Lut::new("x".into(), None, Some(stage)).unwrap_err()
        };
        assert_eq!(refused(|stage| stage.side = 500), LutError::WrongSize(500));
        let count = refused(|stage| {
            stage.colors.pop();
        });
        assert_eq!(
            count,
            LutError::WrongCount {
                expected: 8,
                found: 7
            }
        );
        assert_eq!(
            refused(|stage| stage.domain.high[1] = 0.0),
            LutError::WrongRange
        );
        assert_eq!(
            refused(|stage| stage.colors[0][0] = f32::NAN),
            LutError::NotFinite
        );
        assert_eq!(
            Lut::new("x".into(), None, None).unwrap_err(),
            LutError::NoTable
        );
    }
}
