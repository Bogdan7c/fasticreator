//! Число в записи вместе с единицей.
use crate::codes::named_codes;
use std::time::Duration;

named_codes! {
    pub enum Unit {
        /// Штуки.
        Count = "count",
        Nanoseconds = "ns",
        Bytes = "bytes",
        /// Отсчёты звука: по одному на канал.
        AudioFrames = "audio_frames",
        Pixels = "pixels",
        /// Доля: единица — целое.
        Ratio = "ratio",
        Hertz = "hertz",
        /// Время проекта.
        Ticks = "ticks",
        /// Код причины или ошибки: смысл задаёт метка.
        Code = "code",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    Whole(i64),
    Real(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Value {
    pub number: Number,
    pub unit: Unit,
}

/// Больше девяти квинтиллионов штук или байт не бывает: край берётся вместо отрицательного числа.
fn whole(number: u64) -> Number {
    Number::Whole(i64::try_from(number).unwrap_or(i64::MAX))
}

impl Value {
    pub const fn new(number: Number, unit: Unit) -> Self {
        Self { number, unit }
    }

    pub fn count(count: u64) -> Self {
        Self::new(whole(count), Unit::Count)
    }

    pub fn duration(duration: Duration) -> Self {
        let nanoseconds = u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
        Self::new(whole(nanoseconds), Unit::Nanoseconds)
    }

    pub fn bytes(bytes: u64) -> Self {
        Self::new(whole(bytes), Unit::Bytes)
    }

    pub const fn audio_frames(frames: i64) -> Self {
        Self::new(Number::Whole(frames), Unit::AudioFrames)
    }

    pub fn pixels(pixels: u64) -> Self {
        Self::new(whole(pixels), Unit::Pixels)
    }

    pub const fn ratio(ratio: f64) -> Self {
        Self::new(Number::Real(ratio), Unit::Ratio)
    }

    pub const fn hertz(hertz: f64) -> Self {
        Self::new(Number::Real(hertz), Unit::Hertz)
    }

    pub const fn ticks(ticks: i64) -> Self {
        Self::new(Number::Whole(ticks), Unit::Ticks)
    }

    pub const fn code(code: i64) -> Self {
        Self::new(Number::Whole(code), Unit::Code)
    }
}
