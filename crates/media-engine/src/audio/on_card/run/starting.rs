//! Откуда граф начинает звучать и сколько звука ему нужно до этого места.
use super::GraphRun;
use crate::audio::on_card::{
    allowance::Need,
    listener::Urgency,
    settings::{GraphSettings, frames_of},
    slots::Memory,
    warmth::{Depth, Origin, played},
};
use sound::{Lasting, Onset, Timing};
use std::time::Duration;

/// Откуда граф начинает звучать. Все места — отсчёты проекта.
#[derive(Clone, Copy, Debug)]
pub(in crate::audio) struct Start {
    /// С этого отсчёта придёт вход.
    pub(in crate::audio) from: i64,
    /// С этого отсчёта вход — уже звук, а не прогрев того, кто стоит выше.
    pub(in crate::audio) ready_from: i64,
    /// С этого отсчёта нужен ответ: человеку или тому, кто стоит ниже.
    pub(in crate::audio) needed_from: i64,
    /// С этого отсчёта звук слышит человек.
    pub(in crate::audio) heard_from: i64,
    /// Раньше этого отсчёта звука нет: это начало монтажа или клипа.
    pub(in crate::audio) earliest: i64,
}

impl Start {
    pub(super) const fn at_the_beginning() -> Self {
        Self {
            from: 0,
            ready_from: 0,
            needed_from: 0,
            heard_from: 0,
            earliest: 0,
        }
    }
}

impl GraphRun {
    /// Самый долгий прогрев графа при этих ручках, в отсчётах.
    pub(in crate::audio::on_card) fn longest_warm_up(&self) -> i64 {
        self.depth(self.timing.warm_up).frames
    }

    /// Сколько отсчётов входа прочитать до места `place`, чтобы граф звучал с него как после сплошной игры. Живому графу,
    /// который входа не слышит, читать нечего: свой прогрев он пройдёт сам.
    pub(in crate::audio) fn warm_up_before(&self, place: i64) -> i64 {
        if self.is_live() && !self.hears_entry() {
            return 0;
        }
        self.depth_before(place).frames
    }

    /// Сколько времени можно читать вход до места пуска. `None` — сколько понадобится: файлу спешить некуда.
    pub(in crate::audio) fn patience_for_entry(&self) -> Option<Duration> {
        let live = self.settings().live;
        // Другая половина уйдёт на сам прогрев и на первый ответ.
        self.is_live()
            .then(|| self.listener.allowance.left(&live, Need::Wait) / 2)
    }

    pub(super) fn depth_before(&self, place: i64) -> Depth {
        let (checked, quiet) = (self.show.graph().checked(), self.settings().quiet());
        let needed = self
            .timing
            .warm_up_before(checked, &self.score, quiet, place);
        self.depth(needed)
    }

    fn depth(&self, needed: Lasting) -> Depth {
        depth_of(
            needed,
            &self.timing,
            &self.settings(),
            self.listener.urgency,
        )
    }

    /// Один граф без соседей: первым придёт отсчёт входа `from`, а слышно станет с `heard_from`.
    #[cfg(test)]
    pub(in crate::audio) fn begin(&mut self, from: i64, heard_from: i64) {
        self.begin_at(Start {
            from,
            ready_from: from,
            needed_from: heard_from,
            heard_from,
            earliest: 0,
        });
    }

    /// Начинает звучание заново. Блоки, которые ещё у видеокарты, принадлежат прошлому поколению, и их никто не услышит.
    pub(in crate::audio) fn begin_at(&mut self, start: Start) {
        self.throw_away();
        self.generation = self.generation.next();
        self.score = played(&self.show, self.format);
        self.entry.clear();
        let snapshots = self.snapshots.get_mut();
        if self.start.earliest != start.earliest {
            // Звук до места пуска теперь другой, и состояние тоже.
            snapshots.forget();
        }
        snapshots.begin(start.needed_from);
        self.start = start;
        self.fed = start.from;
        self.history.start_over(start.from);
        self.silent_for = 0;
        self.outlet.start_over(start.from, start.needed_from);
        self.is_standby_silent = false;
        self.rough_for = 0;
        if let Some(standby) = &mut self.standby {
            standby.start_over();
        }
        // Файл проходит весь вход подряд, а живой граф начинает оттуда, откуда этого хватит.
        let from = if !self.is_live() {
            start.from
        } else if self.hears_entry() {
            start.ready_from
        } else {
            (start.needed_from - self.depth_before(start.needed_from).frames).max(start.earliest)
        };
        let origin = self.card_origin(from, start.needed_from);
        self.enters_at = origin.from;
        if let Some(card) = &mut self.card {
            card.start_over(origin, &self.listener.convoy);
        }
        self.plan_next();
    }

    /// Начало на отсчёте `from` ради звука на отсчёте `place`.
    pub(super) fn origin(&self, from: i64, place: i64) -> Origin {
        let exact = |exact_from| Origin::exact(from, exact_from, Memory::Silence);
        // Раньше самого начала ничего не звучало: тишина там и есть верное состояние.
        if from <= self.start.earliest {
            return exact(from);
        }
        let depth = self.depth_before(place);
        let exact_from = depth.exact_after(from);
        if exact_from <= place {
            return exact(exact_from);
        }
        // Прогрева не хватает: такой звук нарастает, иначе эхо повторяло бы его обрыв.
        let frames = frames_of(self.settings().seam, self.format.sample_rate);
        Origin {
            from,
            exact_from: depth.exact_after(from + i64::from(frames)),
            onset: Onset { at: from, frames },
            memory: Memory::Silence,
        }
    }

    /// То же для видеокарты: если по дороге есть снимок, начинают с него.
    pub(super) fn card_origin(&self, from: i64, place: i64) -> Origin {
        let snapshot = self.snapshots.borrow_mut().nearest(from, place);
        snapshot.map_or_else(
            || self.origin(from, place),
            |(at, state)| Origin::exact(at, at, Memory::Snapshot(state)),
        )
    }
}

pub(super) fn depth_of(
    needed: Lasting,
    timing: &Timing,
    settings: &GraphSettings,
    urgency: Urgency,
) -> Depth {
    Depth::new(needed, settings, urgency, timing.rate.hertz())
}
