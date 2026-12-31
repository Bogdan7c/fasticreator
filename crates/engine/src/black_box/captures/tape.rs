//! Лента звука: когда она нужна и кто за ней идёт. Сама она — мегабайты, поэтому стол её только заказывает, а заводят и отпускают её без его
//! замка.
use media_engine::snaps::{SnapRoom, SoundTape};
use std::{mem, sync::Arc, time::Duration};
use trace::Moment;

/// Звук считают по этой частоте и числу каналов: настоящие узнают, только когда карта открыта.
const RATE: f64 = 96_000.0;
const CHANNELS: f64 = 2.0;

/// Звук вокруг беды. Кадров он не ждёт: лента пишется дальше и скоро забудет то, ради чего снимают.
#[derive(Clone, Copy)]
pub(super) enum Hearing {
    Unwanted,
    /// Раньше этого мига он ещё не кончился.
    Until(Moment),
    Taken,
}

impl Hearing {
    pub const fn deadline(self) -> Option<Moment> {
        match self {
            Self::Until(until) => Some(until),
            Self::Unwanted | Self::Taken => None,
        }
    }

    /// Дальше звука не будет: хватит того, что есть.
    pub fn finish(&mut self, now: Moment) {
        if let Self::Until(until) = self {
            *until = (*until).min(now);
        }
    }

    /// Настал ли его срок. Отвечает «да» один раз.
    pub fn is_due(&mut self, now: Moment) -> bool {
        let is_due = self.deadline().is_some_and(|until| now >= until);
        if is_due {
            *self = Self::Taken;
        }
        is_due
    }
}

pub(super) enum Tape {
    /// Звук никому не нужен.
    Idle,
    /// Нужна, но за ней ещё не пошли.
    Wanted,
    /// Её заводят.
    Making,
    Here(Arc<SoundTape>),
    /// Места ей не нашлось, и об этом уже сказано.
    Refused,
}

/// Какую ленту завести.
pub(super) struct TapeOrder {
    samples: usize,
    room: Arc<SnapRoom>,
}

impl TapeOrder {
    /// Вся её память занимается здесь. `None` — места нет.
    pub fn make(self) -> Option<SoundTape> {
        SoundTape::of(self.samples, &self.room)
    }
}

impl Tape {
    pub fn here(&self) -> Option<&Arc<SoundTape>> {
        match self {
            Self::Here(tape) => Some(tape),
            Self::Idle | Self::Wanted | Self::Making | Self::Refused => None,
        }
    }

    /// Нужна, но её ещё нет.
    pub const fn is_coming(&self) -> bool {
        matches!(self, Self::Wanted | Self::Making)
    }

    /// Лента есть, лишь пока звук кому-то нужен. Отдаёт ту, что стала лишней.
    pub fn keep(&mut self, is_needed: bool) -> Option<Arc<SoundTape>> {
        match (&*self, is_needed) {
            (Self::Idle, true) => *self = Self::Wanted,
            (_, true) => {}
            (_, false) => {
                if let Self::Here(tape) = mem::replace(self, Self::Idle) {
                    return Some(tape);
                }
            }
        }
        None
    }

    /// Предел памяти сменили: места могло и прибавиться.
    pub fn try_again(&mut self) {
        if matches!(self, Self::Refused) {
            *self = Self::Idle;
        }
    }

    /// Лента такой длины, если она нужна и за ней ещё не пошли.
    pub fn order(&mut self, length: Duration, room: &Arc<SnapRoom>) -> Option<TapeOrder> {
        if !matches!(self, Self::Wanted) {
            return None;
        }
        *self = Self::Making;
        let samples = length.as_secs_f64() * RATE * CHANNELS;
        Some(TapeOrder {
            samples: samples as usize,
            room: Arc::clone(room),
        })
    }

    /// Ленту принесли. Пока за ней ходили, она могла стать не нужна или прийти другая: тогда отдаёт лишнюю.
    pub fn arrive(&mut self, made: Option<SoundTape>) -> Option<Arc<SoundTape>> {
        let made = made.map(Arc::new);
        if !self.is_coming() {
            return made;
        }
        *self = made.map_or(Self::Refused, Self::Here);
        None
    }
}
