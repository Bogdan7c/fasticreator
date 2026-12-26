//! Докуда досчитано падение: движок спрашивает об этом, чтобы не ждать лишнего.
use crate::{
    engine::{
        plan::{MontagePlan, track::PlaybackClip},
        to_project_time,
    },
    model::physics::Bodies,
};
use media_engine::{time::MediaTime, timeline::Reckoning};
use std::{fmt, sync::Arc};

struct Falls(Arc<dyn Bodies>);

impl fmt::Debug for Falls {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Falls")
    }
}

impl Reckoning for Falls {
    fn is_done_until(&self, at: MediaTime) -> bool {
        self.0.is_ready_until(to_project_time(at))
    }
}

/// Мир у всех клипов монтажа один. `None` — никто не падает.
pub(super) fn reckoning_of(montage: &MontagePlan) -> Option<Arc<dyn Reckoning>> {
    let bodies = montage.clips().find_map(PlaybackClip::bodies)?;
    Some(Arc::new(Falls(bodies)))
}
