//! Что графика меняет у своих деталей снаружи: новые цвета и прорисовка движением Draw. Что и когда,
//! решает модель; здесь это переводится на язык движка.
use super::{
    plan::{MontagePlan, track::PlaybackClip},
    timeline::to_project_time,
};
use crate::model::motion;
use media_engine::timeline::{PartsLook, PartsSource, Repaint, Sketch};
use std::sync::Arc;

/// `None` — содержимое видно как есть.
pub(super) fn parts_of(
    clip: &PlaybackClip,
    montage: Option<&MontagePlan>,
) -> Option<Arc<dyn PartsSource>> {
    let montage = montage?;
    let is_painted = clip.repaint().is_some_and(|repaint| !repaint.is_empty());
    if !is_painted && !clip.motions().draws() && !clip.changes_from_outside() {
        return None;
    }
    // Первой в списке стоит верхняя дорожка, а рисуются детали снизу вверх, как лежат в файле.
    let from_below = montage.visual().tracks().iter().rev();
    let shown = from_below.flat_map(|track| track.clips());
    let shown = shown.filter(|clip| clip.enabled());
    Some(Arc::new(Parts {
        clip: clip.clone(),
        order: shown.map(|clip| clip.id().value()).collect(),
    }))
}

#[derive(Debug)]
struct Parts {
    clip: PlaybackClip,
    /// Клипы содержимого в том порядке, в котором они рисуются.
    order: Vec<u64>,
}

impl PartsSource for Parts {
    fn parts_at(&self, at: media_engine::timeline::Moment<'_>) -> PartsLook {
        let clip = self.clip.worn_at(at);
        let at = to_project_time(at.at);
        let local = clip.local_time(at);
        let changes = clip.repaint().map(|repaint| repaint.changes_at(local));
        let changes = changes.unwrap_or_default().into_iter();
        let sketches = clip.sketches_at(at, self.order.len());
        PartsLook {
            repaints: changes
                .map(|(shade, to)| Repaint { from: shade.0, to })
                .collect(),
            whole: None,
            sketches: self
                .order
                .iter()
                .copied()
                .zip(sketches.into_iter().map(engine_sketch))
                .collect(),
        }
    }
}

pub(super) fn engine_sketch(sketch: motion::Sketch) -> Sketch {
    Sketch {
        line: f64::from(sketch.line),
        fill: f64::from(sketch.fill),
        pen: sketch.pen.map(f64::from),
        passed: f64::from(sketch.passed),
    }
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
