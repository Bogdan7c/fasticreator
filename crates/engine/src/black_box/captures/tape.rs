//! Лента звука: когда она нужна, какой длины и кто за ней идёт. Сама она — мегабайты, поэтому стол её только заказывает, а заводят, удлиняют и
//! отпускают её без его замка.
use media_engine::snaps::{SnapRoom, SoundTape};
use std::{sync::Arc, time::Duration};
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
    /// Пишется дальше, а тем временем её удлиняют.
    Growing(Arc<SoundTape>),
    /// Нужна длиннее, а места нет, и об этом уже сказано. Пишется прежняя.
    Short(Arc<SoundTape>),
    /// Места ей не нашлось, и об этом уже сказано.
    Refused,
}

/// Что сделать: завести ленту или удлинить ту, что есть.
pub(super) struct TapeOrder {
    former: Option<Arc<SoundTape>>,
    samples: usize,
    room: Arc<SnapRoom>,
}

pub(super) enum Made {
    /// `None` — места нет.
    New(Option<SoundTape>),
    Longer {
        does_fit: bool,
    },
}

impl TapeOrder {
    /// Вся память занимается здесь.
    pub fn make(self) -> Made {
        match self.former {
            Some(tape) => Made::Longer {
                does_fit: tape.grow(self.samples, &self.room),
            },
            None => Made::New(SoundTape::of(self.samples, &self.room)),
        }
    }

    /// Сколько места на это уйдёт.
    pub fn bytes(&self) -> u64 {
        SoundTape::lacking_bytes(self.former.as_deref(), self.samples)
    }
}

/// Чем кончился поход за лентой.
#[derive(Default)]
pub(super) struct Arrived {
    /// Пока за ней ходили, она стала не нужна.
    pub left: Option<Arc<SoundTape>>,
    pub is_refused: bool,
}

impl Tape {
    pub fn here(&self) -> Option<&Arc<SoundTape>> {
        match self {
            Self::Here(tape) | Self::Growing(tape) | Self::Short(tape) => Some(tape),
            Self::Idle | Self::Wanted | Self::Making | Self::Refused => None,
        }
    }

    /// Нужна, но её ещё нет.
    pub const fn is_coming(&self) -> bool {
        matches!(self, Self::Wanted | Self::Making)
    }

    /// Лента есть, лишь пока звук кому-то нужен. Отдаёт ту, что стала лишней.
    pub fn keep(&mut self, is_needed: bool) -> Option<Arc<SoundTape>> {
        if is_needed {
            if matches!(self, Self::Idle) {
                *self = Self::Wanted;
            }
            return None;
        }
        let left = self.here().cloned();
        *self = Self::Idle;
        left
    }

    /// Предел памяти сменили: места могло и прибавиться.
    pub fn try_again(&mut self) {
        match self {
            Self::Refused => *self = Self::Idle,
            Self::Short(tape) => *self = Self::Here(Arc::clone(tape)),
            _ => {}
        }
    }

    /// Что сделать, чтобы лента такой длины была, если она нужна и за ней ещё не пошли. Короче её не делают: лишнее уйдёт вместе с ней.
    pub fn order(&mut self, length: Duration, room: &Arc<SnapRoom>) -> Option<TapeOrder> {
        let samples = (length.as_secs_f64() * RATE * CHANNELS) as usize;
        let former = match self {
            Self::Wanted => {
                *self = Self::Making;
                None
            }
            Self::Here(tape) if SoundTape::lacking_bytes(Some(tape), samples) > 0 => {
                let tape = Arc::clone(tape);
                *self = Self::Growing(Arc::clone(&tape));
                Some(tape)
            }
            _ => return None,
        };
        Some(TapeOrder {
            former,
            samples,
            room: Arc::clone(room),
        })
    }

    /// За лентой сходили. Пока ходили, она могла стать не нужна.
    pub fn arrive(&mut self, made: Made) -> Arrived {
        match (made, &*self) {
            (Made::New(made), Self::Making | Self::Wanted) => {
                let is_refused = made.is_none();
                *self = made.map_or(Self::Refused, |tape| Self::Here(Arc::new(tape)));
                Arrived {
                    left: None,
                    is_refused,
                }
            }
            (Made::New(made), _) => Arrived {
                left: made.map(Arc::new),
                is_refused: false,
            },
            (Made::Longer { does_fit }, Self::Growing(tape)) => {
                let tape = Arc::clone(tape);
                *self = if does_fit {
                    Self::Here(tape)
                } else {
                    Self::Short(tape)
                };
                Arrived {
                    left: None,
                    is_refused: !does_fit,
                }
            }
            (Made::Longer { .. }, _) => Arrived::default(),
        }
    }
}
