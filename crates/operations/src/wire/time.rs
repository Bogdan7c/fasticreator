//! Время без потерь: строка с названной единицей.
use super::{Around, Wire, amounts::parse_fraction, mirror};
use crate::{fault::Fault, reasons};
use document::model::{
    keyframe::TimeShift,
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use protocol::RefusalCode;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Время на проводе: «1.5s» или точная дробь секунды «1001/30000s». Тип говорит, от чего оно отсчитано: число одно и
/// то же, а перепутанный отсчёт ставит правку не туда.
macro_rules! clocks {
    ($($(#[$note:meta])* $name:ident = $clock:literal $sign:ident, $about:literal;)+) => {$(
        $(#[$note])*
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl Wire for $name {
            type Model = Time;

            fn read(self, _: &Around<'_>) -> Result<Time, Fault> {
                Sign::$sign.checked(ticks_of(&self.0)?).map(Time::from_ticks)
            }

            fn write(model: &Time) -> Self {
                Self(text_of(model.ticks()))
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> Cow<'static, str> {
                stringify!($name).into()
            }

            fn json_schema(_: &mut SchemaGenerator) -> Schema {
                time_schema($about, $clock, Sign::$sign)
            }
        }
    )+};
}

/// Бывает ли время раньше начала отсчёта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    Any,
    /// Длина, у которой знака нет.
    Positive,
}

impl Sign {
    fn checked(self, ticks: i64) -> Result<i64, Fault> {
        if self == Self::Positive && ticks < 0 {
            let less = Fault::with_code(RefusalCode::OutOfRange, reasons::VALUE_OUT_OF_RANGE);
            return Err(less.with("least", text_of(0)));
        }
        Ok(ticks)
    }

    /// Начало образца, по которому узнают запись времени.
    const fn pattern(self) -> &'static str {
        match self {
            Self::Any => "-?",
            Self::Positive => "",
        }
    }
}

clocks! {
    /// Момент открытого монтажа.
    Moment = "timeline" Any, "Момент монтажа от его начала, без потерь: «1.5s» или точной дробью «1001/30000s».";
    /// Момент внутри клипа.
    ClipMoment = "clip" Any, "Момент от начала клипа, без потерь: «1.5s» или точной дробью «1001/30000s».";
    /// Момент материала.
    SourceMoment = "source" Any, "Момент файла или графики от начала материала: «1.5s» или точной дробью.";
    /// Сдвиг момента монтажа.
    Step = "step" Any, "Сдвиг со знаком: «0.2s», «-1001/30000s».";
    /// Длина.
    Length = "length" Positive, "Длина во времени: «0.5s» или точной дробью «1001/30000s».";
}

/// Начало отсчёта: столько стоит неназванное время.
pub(super) fn zero<T: Wire<Model = Time>>() -> T {
    T::write(&Time::ZERO)
}

pub(super) fn is_zero<T: Wire<Model = Time> + PartialEq>(time: &T) -> bool {
    *time == zero()
}

/// На сколько сдвинуть: то же написание, со знаком.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shift(pub String);

/// Больше знаков после запятой человеку не прочесть: такое время точнее пишется дробью.
const MOST_DECIMALS: usize = 6;

/// Секунды словами: десятичной дробью, если она точна и коротка, иначе простой.
pub(crate) fn text_of(ticks: i64) -> String {
    let (sign, size) = (if ticks < 0 { "-" } else { "" }, ticks.unsigned_abs());
    let second = TICKS_PER_SECOND.unsigned_abs();
    let mut rest = u128::from(size % second);
    let mut decimals = String::new();
    while rest > 0 && decimals.len() < MOST_DECIMALS {
        rest *= 10;
        // Остаток меньше секунды, поэтому очередной знак — одна цифра.
        decimals.push_str(&(rest / u128::from(second)).to_string());
        rest %= u128::from(second);
    }
    if rest == 0 {
        let point = if decimals.is_empty() { "" } else { "." };
        return format!("{sign}{}{point}{decimals}s", size / second);
    }
    let divisor = common_divisor(size, second);
    format!("{sign}{}/{}s", size / divisor, second / divisor)
}

fn common_divisor(mut one: u64, mut other: u64) -> u64 {
    while other > 0 {
        (one, other) = (other, one % other);
    }
    one
}

/// Число тиков. Доля, которой ровно тика нет, встаёт на ближайший: тик — это 1/35 280 000 секунды.
pub(crate) fn ticks_of(text: &str) -> Result<i64, Fault> {
    let broken = || Fault::unreadable("time");
    let seconds = text.strip_suffix('s').ok_or_else(broken)?;
    let (up, down) = parse_fraction(seconds).ok_or_else(broken)?;
    let far = || Fault::with_code(RefusalCode::OutOfRange, reasons::VALUE_OUT_OF_RANGE);
    let scaled = up
        .checked_mul(i128::from(TICKS_PER_SECOND))
        .ok_or_else(far)?;
    let rounded = (scaled.abs() + down / 2) / down * scaled.signum();
    i64::try_from(rounded).map_err(|_| far())
}

impl Wire for Shift {
    type Model = TimeShift;

    fn read(self, _: &Around<'_>) -> Result<TimeShift, Fault> {
        let ticks = ticks_of(&self.0)?;
        Ok(TimeShift::between(Time::ZERO, Time::from_ticks(ticks)))
    }

    fn write(model: &TimeShift) -> Self {
        Self(text_of(model.ticks()))
    }
}

fn time_schema(about: &str, clock: &str, sign: Sign) -> Schema {
    json_schema!({
        "description": about,
        "type": "string",
        "pattern": format!(r"^{}[0-9]+(\.[0-9]+)?(/[0-9]+)?s$", sign.pattern()),
        "x-unit": "seconds",
        "x-clock": clock,
    })
}

impl JsonSchema for Shift {
    fn schema_name() -> Cow<'static, str> {
        "Shift".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        time_schema(
            "Сдвиг со знаком: «0.2s», «-1001/30000s».",
            "shift",
            Sign::Any,
        )
    }
}

/// Отрезок времени: начало входит, конец — нет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["range.empty", "time.negative"]))]
pub struct Span {
    pub start: Moment,
    pub end: Moment,
}

impl Wire for Span {
    type Model = TimeRange;

    fn read(self, around: &Around<'_>) -> Result<TimeRange, Fault> {
        let start = super::field!(around, self.start, "start");
        let end = super::field!(around, self.end, "end");
        TimeRange::new(start, end).map_err(crate::refusals::fault_of_model)
    }

    fn write(model: &TimeRange) -> Self {
        Self {
            start: Moment::write(&model.start()),
            end: Moment::write(&model.end()),
        }
    }
}

mirror! {
    /// Сколько длятся появление и уход.
    struct EndLengths = document::model::project::EndLengths {
        entrance: Length,
        exit: Length,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn time_is_written_shortly_and_read_exactly() {
        let frame = TICKS_PER_SECOND * 1001 / 30000;
        for (ticks, text) in [
            (0, "0s"),
            (TICKS_PER_SECOND * 3 / 2, "1.5s"),
            (-TICKS_PER_SECOND / 4, "-0.25s"),
            (frame, "1001/30000s"),
            (TICKS_PER_SECOND / 3, "1/3s"),
            (1, "1/35280000s"),
        ] {
            assert_eq!(text_of(ticks), text);
            assert_eq!(ticks_of(text).unwrap(), ticks, "{text}");
        }
        for ticks in [i64::MAX, i64::MIN + 1, 123_456_789_012_345, -77] {
            assert_eq!(ticks_of(&text_of(ticks)).unwrap(), ticks);
        }
    }

    #[test]
    fn what_is_not_time_is_refused() {
        for broken in ["1.5", "48f", "s", "1/0s", "1,5s", " 1s", "1e3s", "--1s"] {
            assert_eq!(
                ticks_of(broken).unwrap_err().reason(),
                reasons::VALUE_UNREADABLE,
                "{broken}"
            );
        }
        let far = ticks_of("99999999999999999999s").unwrap_err();
        assert_eq!(far.reason(), reasons::VALUE_OUT_OF_RANGE);
    }

    /// Доля секунды, которой ровно тика нет, встаёт на ближайший тик, а не отбрасывается.
    #[test]
    fn a_rounded_fraction_goes_to_the_nearest_tick() {
        let third = ticks_of("0.333333333s").unwrap();
        assert_eq!(third, TICKS_PER_SECOND / 3);
    }
}
