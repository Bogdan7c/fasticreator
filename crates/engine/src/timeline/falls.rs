//! Падение глазами движка: докуда оно досчитано и не сорвалось ли.
use crate::{
    model::physics::{Bodies, Broken},
    solids::absent_in,
    timeline::to_project_time,
};
use media_engine::{
    stacks::Absent,
    time::{MediaRange, MediaTime},
    timeline::Reckoning,
};
use std::{
    fmt,
    sync::{Arc, OnceLock},
};

pub(crate) struct Falls {
    bodies: Arc<dyn Bodies>,
    /// Спрашивают об этом на каждом кадре, а меняется оно только вместе с монтажом.
    absent: Vec<Absent>,
}

impl Falls {
    pub(crate) fn of(bodies: Arc<dyn Bodies>) -> Self {
        let absent = absent_in(&bodies).into_iter().collect();
        Self { bodies, absent }
    }
}

impl fmt::Debug for Falls {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Falls")
    }
}

impl Reckoning for Falls {
    fn is_done_until(&self, at: MediaTime) -> bool {
        self.bodies.is_ready_until(to_project_time(at))
    }

    fn broken_within(&self, within: MediaRange) -> Option<u64> {
        let Broken { over, number } = self.bodies.broken()?;
        let [start, end] = [within.start, within.end].map(to_project_time);
        // Момент рисуют по прошлому шагу и по нынешнему, а `over` начинается с первого, которого нет: до него верно всё.
        (over.start < end && start < over.end).then_some(number)
    }

    fn absent(&self) -> &[Absent] {
        &self.absent
    }

    fn recounted(&self) -> u64 {
        self.bodies.recounted()
    }

    fn is_source_whole(&self, go_on: &dyn Fn() -> bool) -> bool {
        self.bodies.is_source_whole(go_on)
    }
}

/// Мир у всех клипов монтажа один, и расчёт они называют один и тот же: по этому его и узнают.
#[derive(Default)]
pub(super) struct OneWorld(OnceLock<Arc<dyn Reckoning>>);

impl OneWorld {
    pub(super) fn of(&self, bodies: Option<Arc<dyn Bodies>>) -> Option<Arc<dyn Reckoning>> {
        let bodies = bodies?;
        Some(self.0.get_or_init(|| Arc::new(Falls::of(bodies))).clone())
    }
}
