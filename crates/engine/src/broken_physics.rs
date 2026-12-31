//! Верить ли физике отрезка.
//!
//! Расчёт, который сорвался, плеер не останавливает: предметы просто стоят. Ролику, готовому кадру и ответу программе этого мало: они
//! выдали бы стоящее за упавшее. Здесь собрано, на чьи расчёты отрезок опирается, и не сорвался ли какой-нибудь из них.
use crate::{
    model::{
        physics::{Bodies, Broken},
        time::Time,
    },
    plan::{MontagePlan, PlaybackPlan, track::PlaybackTrack},
};
use std::{
    ops::Range,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Бросает долгую работу, как только сорвётся физика, на которой она стоит. Останавливает её та же отмена, что и просьба человека, поэтому
/// недописанное убирают и на место не ставят.
pub(crate) struct PhysicsGuard<'a> {
    physics: &'a PhysicsWatch,
    cancel: &'a AtomicBool,
    has_stopped: bool,
}

impl<'a> PhysicsGuard<'a> {
    pub(crate) const fn new(physics: &'a PhysicsWatch, cancel: &'a AtomicBool) -> Self {
        Self {
            physics,
            cancel,
            has_stopped: false,
        }
    }

    /// Можно ли работать дальше. Кадр ждёт расчёта, поэтому, дорисованный, он уже знает, можно ли ему верить.
    pub(crate) fn may_go_on(&mut self) -> bool {
        if self.physics.has_broken() {
            self.has_stopped = true;
            self.cancel.store(true, Ordering::Relaxed);
        }
        !self.has_stopped
    }

    /// Бросил ли работу он сам: человек этого не просил, и отменой такой конец не называют.
    pub(crate) const fn has_stopped(&self) -> bool {
        self.has_stopped
    }
}

/// Расчёты, на которые опирается отрезок. Спрашивать о них можно сколько угодно: монтаж для этого заново не обходят.
pub struct PhysicsWatch {
    /// Расчёт и время, в которое он нужен. У содержимого составного клипа оно своё.
    needed: Vec<(Arc<dyn Bodies>, Range<Time>)>,
}

impl PhysicsWatch {
    pub(crate) fn over(plan: &PlaybackPlan, within: Range<Time>) -> Self {
        let mut watch = Self { needed: Vec::new() };
        let mut seen = Vec::new();
        watch.look_into(plan, (plan.montage(), within), &mut seen);
        watch
    }

    /// За расчётами всего монтажа.
    pub fn of_whole(plan: &PlaybackPlan) -> Self {
        Self::over(plan, Time::ZERO..plan.duration())
    }

    /// Номера сбоев, из-за которых предметы стоят в то самое время, которое нужно. Отвечает сразу и сам расчёта не ждёт.
    pub fn breaks(&self) -> impl Iterator<Item = u64> {
        self.needed.iter().filter_map(|(bodies, within)| {
            let Broken { over, number } = bodies.broken()?;
            (over.start < within.end && within.start < over.end).then_some(number)
        })
    }

    /// Сорвался ли расчёт в то самое время, которое нужно.
    pub(crate) fn has_broken(&self) -> bool {
        self.breaks().next().is_some()
    }

    /// `seen` — содержимое, куда уже заглядывали: одна графика бывает в монтаже сотню раз.
    fn look_into<'a>(
        &mut self,
        plan: &'a PlaybackPlan,
        (montage, within): (&'a MontagePlan, Range<Time>),
        seen: &mut Vec<*const MontagePlan>,
    ) {
        if seen.contains(&ptr::from_ref(montage)) {
            return;
        }
        seen.push(ptr::from_ref(montage));
        let tracks = montage.visual().tracks().iter();
        let tracks = tracks.chain(montage.audio().tracks());
        let clips = tracks
            .filter(|track| track.contributes_to_output())
            .flat_map(PlaybackTrack::clips)
            .filter(|clip| {
                let span = clip.timeline();
                clip.enabled() && span.start() < within.end && within.start < span.end()
            });
        for clip in clips {
            if let Some(bodies) = clip.bodies()
                && !self
                    .needed
                    .iter()
                    .any(|(known, _)| Arc::ptr_eq(known, &bodies))
            {
                self.needed.push((bodies, within.clone()));
            }
            if let Some(inner) = plan.inside_of(clip) {
                // Переход и смена скорости заглядывают и за показанный кусок, поэтому содержимое берут целиком.
                self.look_into(plan, (inner, Time::ZERO..inner.duration()), seen);
            }
        }
    }
}
