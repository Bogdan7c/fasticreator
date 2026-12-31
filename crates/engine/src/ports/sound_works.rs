//! О чём просят звукового мастера: сами отсчёты, их измерения, события партитуры или путь графа. Монтаж и микшер у них одни.
use super::{
    measures::{score, sound},
    sounds::{SoundCraft, SoundOrder},
    studio::Craft,
    workshop::Kit,
};
use kernel::Supply;
use protocol::{Refusal, Value};
use std::sync::atomic::AtomicBool;

pub(super) enum SoundWork {
    Sound(SoundOrder),
    Measure(sound::Question),
    Events(score::EventsQuestion),
    Route(score::RouteQuestion),
}

/// Что вышло. Просивший знает, чего ждал.
pub(super) enum SoundMade {
    Lent(Supply),
    Told(Value),
}

impl Craft for SoundCraft {
    type Order = SoundWork;
    type Made = SoundMade;

    fn make(
        &mut self,
        order: SoundWork,
        kit: Kit,
        stop: &AtomicBool,
    ) -> Result<SoundMade, Refusal> {
        let told = match order {
            SoundWork::Sound(order) => return self.hand(order, &kit, stop).map(SoundMade::Lent),
            SoundWork::Measure(question) => question.answer(self, &kit, stop),
            SoundWork::Events(question) => question.answer(self, &kit, stop),
            SoundWork::Route(question) => question.answer(self, &kit, stop),
        };
        told.map(SoundMade::Told)
    }

    fn rest(&mut self) {
        self.put_away();
    }
}
