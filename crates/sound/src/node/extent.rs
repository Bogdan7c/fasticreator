//! Сколько длится задержка, хвост или прогрев узла.
use crate::{settling::Settling, time::SampleRate};
use property::Id;

/// Наибольшие значения ручек за всё звучание: по ним берётся запас.
pub type Peaks<'a> = &'a dyn Fn(Id) -> f32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Length {
    Frames(u32),
    Seconds(f64),
}

impl Length {
    pub fn frames(self, rate: SampleRate) -> u64 {
        match self {
            Self::Frames(frames) => u64::from(frames),
            Self::Seconds(seconds) => rate.frames_in(seconds),
        }
    }
}

/// Длительность из описания: постоянная или зависящая от ручек.
#[derive(Clone, Debug, PartialEq)]
pub enum Extent {
    Fixed(Length),
    /// Столько секунд, сколько стоит на ручке.
    Knob(Id),
    /// Повторы, каждый тише прошлого: идут через `every` секунд, и от каждого остаётся доля `share`.
    Repeats {
        every: Id,
        share: Id,
    },
    /// Равномерное затухание. На ручке стоит, за сколько секунд звук падает на 60 дБ: так длину эха меряют в залах.
    Fades(Id),
    /// Одно за другим.
    Sum(Box<[Self; 2]>),
}

/// Доля громкости, до которой звук падает за время на ручке затухания: −60 дБ.
const FADED: f64 = 1e-3;

impl Extent {
    pub const NONE: Self = Self::Fixed(Length::Frames(0));

    /// Известно ли по одному описанию, что длительности нет вовсе.
    pub fn is_none(&self) -> bool {
        match self {
            Self::Fixed(Length::Frames(frames)) => *frames == 0,
            Self::Fixed(Length::Seconds(seconds)) => *seconds == 0.0,
            Self::Knob(_) | Self::Repeats { .. } | Self::Fades(_) => false,
            Self::Sum(parts) => parts.iter().all(Self::is_none),
        }
    }

    /// Ручки, от которых длительность зависит.
    pub(crate) fn knobs(&self) -> impl Iterator<Item = Id> {
        let knobs = match self {
            Self::Fixed(_) => Vec::new(),
            Self::Knob(knob) | Self::Fades(knob) => vec![*knob],
            Self::Repeats { every, share } => vec![*every, *share],
            Self::Sum(parts) => parts.iter().flat_map(Self::knobs).collect(),
        };
        knobs.into_iter()
    }

    /// `quiet` — доля громкости, ниже которой звука уже не слышно.
    pub fn lasting(&self, rate: SampleRate, peaks: Peaks<'_>, quiet: f32) -> Lasting {
        self.settling(rate, peaks, quiet).lasting(quiet)
    }

    /// То же, но с разбором, что здесь задержка, а что затухание: узлы, стоящие подряд, складывают их по-разному.
    pub(crate) fn settling(&self, rate: SampleRate, peaks: Peaks<'_>, quiet: f32) -> Settling {
        let steady = |frames| Settling::steady(Lasting::Frames(frames));
        match self {
            Self::Fixed(length) => steady(length.frames(rate)),
            Self::Sum(parts) => {
                let [first, second] = &**parts;
                let first = first.settling(rate, peaks, quiet);
                first.then(second.settling(rate, peaks, quiet))
            }
            Self::Fades(knob) => {
                let times = (f64::from(quiet).ln() / FADED.ln()).max(0.0);
                Settling::decay(rate.frames_in(f64::from(peaks(*knob)) * times) as f64)
            }
            Self::Knob(knob) => steady(rate.frames_in(f64::from(peaks(*knob)))),
            Self::Repeats { every, share } => {
                let share = f64::from(peaks(*share).abs());
                if share >= 1.0 {
                    return Settling::steady(Lasting::Endless);
                }
                let every = rate.frames_in(f64::from(peaks(*every)));
                // Первый повтор слышен целиком, даже когда за ним ничего нет.
                let first = steady(every);
                if share <= 0.0 {
                    return first;
                }
                let repeats = (f64::from(quiet).ln() / share.ln()).ceil().max(0.0);
                first.then(Settling::decay(every as f64 * repeats))
            }
        }
    }
}

/// Длительность в отсчётах.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lasting {
    Frames(u64),
    /// Не кончается никогда: повтор не становится тише.
    Endless,
}

impl Lasting {
    pub const NONE: Self = Self::Frames(0);

    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        match (self, other) {
            (Self::Frames(own), Self::Frames(other)) => Self::Frames(own.saturating_add(other)),
            _ => Self::Endless,
        }
    }

    /// `None` — конца нет.
    pub const fn frames(self) -> Option<u64> {
        match self {
            Self::Frames(frames) => Some(frames),
            Self::Endless => None,
        }
    }
}
