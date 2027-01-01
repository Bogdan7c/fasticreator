//! Верить ли физике отрезка.
//!
//! Расчёт, который сорвался, плеер не останавливает: предметы просто стоят. Ролику, готовому кадру и ответу программе этого мало: они
//! выдали бы стоящее за упавшее. Здесь собрано, на чьи расчёты отрезок опирается, и не сорвался ли какой-нибудь из них.
use media_engine::{
    stacks::Absent,
    time::{Frames, MediaRange, MediaTime},
    timeline::{Leaning, Timeline},
};
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
};

/// Почему работу, которая стоит на физике, пришлось бросить.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Halt {
    /// Расчёт сорвался, и предметы повисли.
    Broke,
    /// Файл с готовым падением подвёл посреди дела, и падение считают заново. Начало уже нарисовано по прежнему, и продолжать его новым нельзя.
    Recounted,
}

/// Бросает долгую работу, как только физика, на которой она стоит, сорвётся или начнётся заново. Останавливает её та же отмена, что и просьба человека, поэтому
/// недописанное убирают и на место не ставят.
pub(crate) struct PhysicsGuard<'a> {
    physics: &'a PhysicsWatch,
    cancel: &'a AtomicBool,
    halted: Option<Halt>,
}

impl<'a> PhysicsGuard<'a> {
    pub(crate) const fn new(physics: &'a PhysicsWatch, cancel: &'a AtomicBool) -> Self {
        Self {
            physics,
            cancel,
            halted: None,
        }
    }

    /// Можно ли работать дальше. Кадр ждёт расчёта, поэтому, дорисованный, он уже знает, можно ли ему верить.
    pub(crate) fn may_go_on(&mut self) -> bool {
        if self.halted.is_none() {
            self.halted = self.physics.halts();
        }
        if self.halted.is_some() {
            self.cancel.store(true, Ordering::Relaxed);
        }
        self.halted.is_none()
    }

    /// Почему он бросил работу сам. Человек этого не просил, и отменой такой конец не называют.
    pub(crate) const fn halted(&self) -> Option<Halt> {
        self.halted
    }
}

/// Расчёты, на которые опирается отрезок. Спрашивать о них можно сколько угодно: монтаж для этого заново не обходят.
///
/// Какое время какого расчёта нужно, говорит сам монтаж ([`Timeline::picture_leans_on`]): он один знает, каким куском графики её показали
/// переходы, обрезка и скорость.
pub struct PhysicsWatch(Vec<Leaning>);

impl PhysicsWatch {
    /// За картинкой этих кадров.
    pub(crate) fn of_picture(timeline: &Timeline, frames: &Frames) -> Self {
        Self(timeline.picture_leans_on(frames))
    }

    /// За его звуком: стуком предметов и ответами инструментов на удары.
    pub(crate) fn of_sound(timeline: &Timeline, span: MediaRange) -> Self {
        Self(timeline.sound_leans_on(span))
    }

    /// За готовым роликом: в нём есть и то, и другое.
    pub(crate) fn of_film(timeline: &Timeline, frames: &Frames, span: MediaRange) -> Self {
        let Self(mut needed) = Self::of_picture(timeline, frames);
        needed.extend(timeline.sound_leans_on(span));
        Self(needed)
    }

    /// За всем монтажом.
    pub fn of_whole(timeline: &Timeline) -> Self {
        let whole = MediaRange::new(MediaTime::ZERO, timeline.duration);
        let frames = Frames::of_montage(whole, timeline.frame_rate);
        Self::of_film(timeline, &frames, whole)
    }

    /// Кончились ли все эти расчёты, чем бы они ни кончились.
    pub fn is_counted(&self) -> bool {
        self.0.iter().all(Leaning::is_done)
    }

    /// Дошли ли все эти расчёты до этого времени. Оно у каждого своё, от начала того монтажа, где он идёт.
    pub(crate) fn is_counted_until(&self, at: MediaTime) -> bool {
        self.0.iter().all(|leaning| leaning.is_done_until(at))
    }

    /// Номера сбоев, из-за которых предметы стоят в то самое время, которое нужно. Отвечает сразу и сам расчёта не ждёт.
    pub fn breaks(&self) -> impl Iterator<Item = u64> {
        self.0.iter().filter_map(Leaning::broken)
    }

    /// Сорвался ли расчёт в то самое время, которое нужно.
    pub(crate) fn has_broken(&self) -> bool {
        self.breaks().next().is_some()
    }

    /// Начинали ли какой-нибудь из этих расчётов заново. Монтаж собран по прежнему: и места предметов, и удары, на которые отвечают звук и пыль.
    pub(crate) fn is_recounted(&self) -> bool {
        self.0.iter().any(|leaning| leaning.recounted() > 0)
    }

    /// Чего не хватает этим расчётам: с недостающим они вышли бы другими. Ждут этого или отказываются, но в файл не пишут.
    pub(crate) fn absent(&self) -> BTreeSet<Absent> {
        let absent = self.0.iter().flat_map(Leaning::absent);
        absent.copied().collect()
    }

    fn halts(&self) -> Option<Halt> {
        if self.has_broken() {
            Some(Halt::Broke)
        } else {
            self.is_recounted().then_some(Halt::Recounted)
        }
    }

    /// Сверяет до конца файлы, из которых взяты готовые падения, пока `go_on` отвечает «да». `false` — хоть один подвёл, и монтаж собирают снова.
    pub(crate) fn has_whole_sources(&self, go_on: &dyn Fn() -> bool) -> bool {
        // Спрашивают всех: подвести могли и два файла сразу.
        let is_whole = |leaning: &Leaning| leaning.is_source_whole(go_on);
        let let_down = self.0.iter().filter(|leaning| !is_whole(leaning)).count();
        let_down == 0
    }
}
