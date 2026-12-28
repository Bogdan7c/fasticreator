//! Числа с названной единицей. Голого числа без единицы в языке нет: её видно в схеме как `x-unit`.
use super::{Around, Wire, mirror};
use crate::{fault::Fault, reasons};
use document::model::{
    mask::MaskVector,
    rational::Rational,
    sound_mix::{Balance as ModelBalance, Volume as ModelVolume},
};
use protocol::RefusalCode;
use schemars::{JsonSchema, Schema, SchemaGenerator, generate::Contract, json_schema};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Дальше этого числа в языке не ходят. Самой размашистой ручке хватает миллиона, а суммы и произведения чисел до этого
/// предела одинарная точность ещё держит: за ним сумма двух верных чисел стала бы бесконечностью, и проект с ней не
/// открылся бы. Это предел записи, а не вкуса, поэтому настройки у него нет.
const FURTHEST: f64 = 10_000_000.0;

/// Счётчик титра идёт и к миллиардам, а считает двойной точностью: целые она до этого предела держит точно.
const FURTHEST_COUNT: f64 = 1_000_000_000_000_000.0;

/// Дробное число: в документе бывает и одинарной, и двойной точности.
pub trait Real: Copy {
    fn size(self) -> f64;
}

impl Real for f32 {
    fn size(self) -> f64 {
        f64::from(self).abs()
    }
}

impl Real for f64 {
    fn size(self) -> f64 {
        self.abs()
    }
}

/// Не ушло ли число за предел. Слишком большое число одинарной точности приходит сюда уже бесконечностью.
fn within(number: impl Real, furthest: f64) -> Result<(), Fault> {
    if number.size() <= furthest {
        return Ok(());
    }
    let far = Fault::with_code(RefusalCode::OutOfRange, reasons::VALUE_OUT_OF_RANGE);
    Err(far.with("least", -furthest).with("most", furthest))
}

macro_rules! amounts {
    ($($(#[$note:meta])* $name:ident = $unit:literal, up to $furthest:ident;)+) => {$(
        $(#[$note])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name<F = f32>(pub F);

        impl<F: Real> Wire for $name<F> {
            type Model = F;

            fn read(self, _: &Around<'_>) -> Result<F, Fault> {
                within(self.0, $furthest).map(|()| self.0)
            }

            fn write(model: &F) -> Self {
                Self(*model)
            }
        }

        impl<F> JsonSchema for $name<F> {
            fn inline_schema() -> bool {
                true
            }

            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            /// Прочитать можно и число за пределом: оно могло остаться в проекте прежней версии.
            fn json_schema(generator: &mut SchemaGenerator) -> Schema {
                let mut schema = json_schema!({"type": "number", "x-unit": $unit});
                if *generator.contract() == Contract::Deserialize {
                    schema.insert("minimum".to_owned(), (-$furthest).into());
                    schema.insert("maximum".to_owned(), $furthest.into());
                }
                schema
            }
        }
    )+};
}

amounts! {
    Percent = "percent", up to FURTHEST;
    Degrees = "degrees", up to FURTHEST;
    /// Пиксели проекта.
    Pixels = "project_pixels", up to FURTHEST;
    /// Точки самого клипа, пока его не увеличили и не повернули.
    ClipPoints = "clip_points", up to FURTHEST;
    /// Доля от нуля до единицы.
    Share = "share", up to FURTHEST;
    Hertz = "hertz", up to FURTHEST;
    /// Высота звука: 69 — ля первой октавы.
    Semitones = "semitones", up to FURTHEST;
    /// Темп: четвертей в минуту.
    BeatsPerMinute = "beats_per_minute", up to FURTHEST;
    PercentPerSecond = "percent_per_second", up to FURTHEST;
    DegreesPerSecond = "degrees_per_second", up to FURTHEST;
    /// Число без единицы: сколько раз, во сколько раз, номер.
    Plain = "none", up to FURTHEST;
    /// Число в единицах той ручки, к которой оно относится.
    OfKnob = "of_knob", up to FURTHEST;
    /// Число, которое показывает счётчик титра.
    Counted = "none", up to FURTHEST_COUNT;
}

/// Место или размер. Меру называет поле, в котором он стоит.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "PointIn{A}")]
pub struct Point<A> {
    /// Вправо.
    pub x: A,
    /// Вниз.
    pub y: A,
}

/// Место в пикселях проекта от середины кадра.
pub type FramePoint = Point<Pixels>;
/// Место на клипе от его середины, в точках самого клипа.
pub type ClipPoint = Point<ClipPoints>;
/// Место в долях сторон картинки.
pub type SharePoint = Point<Share>;

impl<A: Wire<Model = f32>> Wire for Point<A> {
    type Model = MaskVector;

    fn read(self, around: &Around<'_>) -> Result<MaskVector, Fault> {
        let x = self.x.read(around).map_err(|fault| fault.inside("x"))?;
        let y = self.y.read(around).map_err(|fault| fault.inside("y"))?;
        Ok(MaskVector::new(x, y))
    }

    fn write(model: &MaskVector) -> Self {
        Self {
            x: A::write(&model.x),
            y: A::write(&model.y),
        }
    }
}

/// Точная дробь: «2», «1.25» или «30000/1001».
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ratio(pub String);

impl Ratio {
    pub(crate) fn of(ratio: Rational) -> Self {
        let (up, down) = (ratio.numerator(), ratio.denominator());
        Self(if down == 1 {
            up.to_string()
        } else {
            format!("{up}/{down}")
        })
    }

    /// `None` — это не дробь или она не влезает в точную запись.
    pub(crate) fn parse(&self) -> Option<Rational> {
        let (up, down) = parse_fraction(&self.0)?;
        Rational::new(u64::try_from(up).ok()?, u64::try_from(down).ok()?)
    }
}

/// «1001/30000» и «1.25» — числитель и знаменатель. Знак бывает только у числителя.
pub(super) fn parse_fraction(text: &str) -> Option<(i128, i128)> {
    let (up, down) = text.split_once('/').unwrap_or((text, "1"));
    let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let down: i128 = is_digits(down).then(|| down.parse().ok())??;
    let (sign, digits) = up.strip_prefix('-').map_or((1, up), |rest| (-1, rest));
    let (whole, part) = digits.split_once('.').unwrap_or((digits, "0"));
    if !is_digits(whole) || !is_digits(part) || down == 0 {
        return None;
    }
    // Больше знаков, чем различает тик времени, ничего не добавят, а точную дробь переполнили бы.
    let scale = 10_i128.checked_pow(u32::try_from(part.len()).ok()?)?;
    let whole: i128 = whole.parse().ok()?;
    let up = whole.checked_mul(scale)?.checked_add(part.parse().ok()?)?;
    Some((sign * up, down.checked_mul(scale)?))
}

impl Wire for Ratio {
    type Model = Rational;

    fn read(self, _: &Around<'_>) -> Result<Rational, Fault> {
        self.parse().ok_or_else(|| Fault::unreadable("ratio"))
    }

    fn write(model: &Rational) -> Self {
        Self::of(*model)
    }
}

impl JsonSchema for Ratio {
    fn schema_name() -> Cow<'static, str> {
        "Ratio".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Точная дробь: «2», «1.25» или «30000/1001».",
            "type": "string",
            "pattern": r"^[0-9]+(\.[0-9]+)?(/[0-9]+)?$",
        })
    }
}

/// Громкость в децибелах; ниже края шкалы — тишина.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Decibels(pub f64);

impl Wire for Decibels {
    type Model = ModelVolume;

    fn read(self, _: &Around<'_>) -> Result<ModelVolume, Fault> {
        Ok(ModelVolume::from_db(self.0))
    }

    fn write(model: &ModelVolume) -> Self {
        Self(model.db())
    }
}

impl JsonSchema for Decibels {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Decibels".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "number", "x-unit": "decibels",
            "x-minimum": ModelVolume::SILENT.db(), "x-maximum": ModelVolume::LOUDEST.db(),
        })
    }
}

/// Сдвиг между каналами: −100 — только левый, 100 — только правый.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Balance(pub f64);

impl Wire for Balance {
    type Model = ModelBalance;

    fn read(self, _: &Around<'_>) -> Result<ModelBalance, Fault> {
        Ok(ModelBalance::from_percent(self.0))
    }

    fn write(model: &ModelBalance) -> Self {
        Self(f64::from(model.percent()))
    }
}

impl JsonSchema for Balance {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Balance".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "number", "x-unit": "percent", "x-minimum": -100, "x-maximum": 100})
    }
}

mirror! {
    /// Прямоугольник в точках клипа: у титра это буквы, а не весь кадр.
    struct Area = document::model::project::LaidArea {
        /// Середина от середины клипа.
        center: ClipPoint,
        size: ClipPoint,
    }
}

mirror! {
    /// Прямоугольник в кадре проекта.
    struct FrameArea = document::model::project::LaidArea {
        /// Середина от середины кадра.
        center: FramePoint,
        size: FramePoint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ratio_is_exact_in_both_writings() {
        let ratio = |text: &str| Ratio(text.to_owned()).parse().map(Ratio::of);
        let same = |text: &str| Some(Ratio(text.to_owned()));
        assert_eq!(ratio("30000/1001"), same("30000/1001"));
        assert_eq!(ratio("1.25"), same("5/4"));
        assert_eq!(ratio("2.0"), same("2"));
        for broken in ["", "1/0", "-1", "1/", "a", "1.", ".5", "1/2/3", "1e3"] {
            assert_eq!(ratio(broken), None, "{broken}");
        }
    }
}
