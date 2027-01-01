//! Повтор ключей: после последнего ключа ход начинается снова или идёт назад.
//!
//! Повтор живой: ключи остаются только у первого прохода, и правка одного видна во всех. Когда
//! разрез отнимает у клипа начало прохода, нужные ключи выписываются, а дальше повтор продолжается.
use super::{Easing, KeyValue, Keyframe, KeyframeTrack};
use crate::model::time::Time;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepeatWay {
    /// С первого ключа.
    Again,
    /// Туда и обратно.
    BackAndForth,
}

essence::essence! {
    enum RepeatWay { Again, BackAndForth }
}

impl RepeatWay {
    pub const ALL: [Self; 2] = [Self::Again, Self::BackAndForth];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Again => "Repeat",
            Self::BackAndForth => "Ping-pong",
        }
    }
}

/// Как и с какого места повторять.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeat {
    pub way: RepeatWay,
    /// Ключи раньше этого времени играются один раз.
    pub from: Time,
}

essence::essence! {
    struct Repeat { way, from }
}

impl Repeat {
    /// Повторяются все ключи.
    pub const fn whole(way: RepeatWay) -> Self {
        Self {
            way,
            from: Time::ZERO,
        }
    }
}

/// Проход, который повторяется: от первого своего ключа до последнего.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cycle {
    way: RepeatWay,
    first: Time,
    last: Time,
}

/// В какую сторону идёт проход.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heading {
    Forth,
    Back,
}

impl Cycle {
    fn length(self) -> i64 {
        self.last.ticks() - self.first.ticks()
    }

    pub const fn way(self) -> RepeatWay {
        self.way
    }

    pub const fn end(self) -> Time {
        self.last
    }

    /// Проход, на который попадает `at`. Общий миг двух проходов принадлежит первому из них.
    fn number_at(self, at: Time) -> i64 {
        ((at.ticks() - self.first.ticks() - 1) / self.length()).max(0)
    }

    fn start_of(self, number: i64) -> i64 {
        self.first.ticks() + self.length() * number
    }

    const fn heading(self, number: i64) -> Heading {
        match self.way {
            RepeatWay::BackAndForth if number % 2 == 1 => Heading::Back,
            _ => Heading::Forth,
        }
    }

    /// Какой миг первого прохода показан в `at`.
    pub fn folded(self, at: Time) -> (Time, Heading) {
        if at <= self.last {
            return (at, Heading::Forth);
        }
        let number = self.number_at(at);
        let passed = at.ticks() - self.start_of(number);
        let heading = self.heading(number);
        let place = match heading {
            Heading::Forth => self.first.ticks() + passed,
            Heading::Back => self.last.ticks() - passed,
        };
        (Time::from_ticks(place), heading)
    }

    /// Где ещё до `end` встретится ключ `at`. Сам он в список не входит.
    pub fn echoes(self, at: Time, end: Time) -> impl Iterator<Item = Time> {
        let is_inside = at >= self.first && at <= self.last;
        let numbers = (1..).take_while(move |number| self.start_of(*number) <= end.ticks());
        let places = numbers.map(move |number| {
            let passed = match self.heading(number) {
                Heading::Forth => at.ticks() - self.first.ticks(),
                Heading::Back => self.last.ticks() - at.ticks(),
            };
            Time::from_ticks(self.start_of(number) + passed)
        });
        places.filter(move |place| is_inside && *place <= end)
    }
}

impl<V: KeyValue> KeyframeTrack<V> {
    pub const fn repeat(&self) -> Option<Repeat> {
        self.repeat
    }

    /// Без ключей повторять нечего: иначе повтор ожил бы у первого же нового ключа.
    /// Та же дорожка с таким повтором: им собирают её из описания.
    #[must_use]
    pub fn repeating(mut self, repeat: Option<Repeat>) -> Self {
        self.set_repeat(repeat);
        self
    }

    pub(crate) fn set_repeat(&mut self, repeat: Option<Repeat>) {
        self.repeat = repeat.filter(|_| self.is_animated());
    }

    /// Проход, если он есть: одному ключу повторять нечего.
    pub fn cycle(&self) -> Option<Cycle> {
        let repeat = self.repeat?;
        let first = self.keys().iter().find(|key| key.at >= repeat.from)?.at;
        let last = self.keys().last()?.at;
        (first < last).then_some(Cycle {
            way: repeat.way,
            first,
            last,
        })
    }

    /// Дорожка для отрезка `[start, end]`, который начинается позже начала прохода: ключи видимых
    /// проходов выписаны. Если целый проход помещается в отрезок, дальше повторяется он.
    pub(super) fn unrolled(&self, cycle: Cycle, start: Time, end: Time) -> Self {
        let number = cycle.number_at(start);
        let mut keys = Vec::new();
        if number == 0 {
            keys.extend(self.keys().iter().cloned());
        } else {
            self.write_pass(cycle, number, &mut keys);
        }
        let next = number + 1;
        let next_starts = Time::from_ticks(cycle.start_of(next));
        self.write_pass(cycle, next, &mut keys);
        let is_whole = cycle.start_of(next + 1) <= end.ticks();
        // Обратный проход сам станет прямым: ключи у него уже переставлены.
        let from = keys
            .iter()
            .rev()
            .find(|key| key.at <= next_starts.next_tick(cycle.way));
        let from = from.map_or(next_starts, |key| key.at);
        let mut whole = Self::from_keys(keys).unwrap_or_else(|_| self.clone());
        whole.repeat = is_whole.then_some(Repeat {
            way: cycle.way,
            from,
        });
        whole
    }

    /// Выписывает ключи прохода `number`.
    fn write_pass(&self, cycle: Cycle, number: i64, keys: &mut Vec<Keyframe<V>>) {
        let own: Vec<_> = self
            .keys()
            .iter()
            .filter(|key| key.at >= cycle.first)
            .collect();
        let place = |at: Time| {
            let passed = match cycle.heading(number) {
                Heading::Forth => at.ticks() - cycle.first.ticks(),
                Heading::Back => cycle.last.ticks() - at.ticks(),
            };
            Time::from_ticks(cycle.start_of(number) + passed)
        };
        match cycle.heading(number) {
            Heading::Forth => {
                for key in own {
                    let at = place(key.at);
                    push(keys, Keyframe { at, ..key.clone() });
                }
            }
            Heading::Back => {
                for (index, key) in own.iter().enumerate().rev() {
                    let before = index.checked_sub(1).map(|index| own[index]);
                    let at = place(key.at);
                    let value = key.value.turned();
                    match before {
                        // Назад скачок случается сразу, а потом значение стоит.
                        Some(before) if before.easing == Easing::Hold => {
                            let easing = Easing::Hold;
                            push(keys, Keyframe { at, value, easing });
                            let value = before.value.turned();
                            push(keys, Keyframe { at, value, easing });
                        }
                        before => {
                            let easing = before.map_or(Easing::default(), |key| key.easing);
                            let easing = easing.reversed();
                            push(keys, Keyframe { at, value, easing });
                        }
                    }
                }
            }
        }
    }
}

/// Дописывает ключ. На месте предыдущего встаёт общий ключ, а если значения разные, это скачок:
/// второй ключ стоит мигом позже.
fn push<V: KeyValue>(keys: &mut Vec<Keyframe<V>>, mut key: Keyframe<V>) {
    if let Some(last) = keys.last_mut().filter(|last| last.at >= key.at) {
        if let Some(shared) = last.value.met(&key.value) {
            last.value = shared;
            last.easing = key.easing;
            return;
        }
        last.easing = Easing::Hold;
        key.at = Time::from_ticks(last.at.ticks() + 1);
    }
    keys.push(key);
}

trait NextTick {
    /// Первый ключ прохода «снова» стоит мигом позже его начала, если начался он скачком.
    fn next_tick(self, way: RepeatWay) -> Self;
}

impl NextTick for Time {
    fn next_tick(self, way: RepeatWay) -> Self {
        match way {
            RepeatWay::Again => Self::from_ticks(self.ticks() + 1),
            RepeatWay::BackAndForth => self,
        }
    }
}

#[cfg(test)]
#[path = "repeat_tests.rs"]
mod tests;
