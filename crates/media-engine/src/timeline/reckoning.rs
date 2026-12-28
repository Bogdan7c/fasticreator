//! Расчёт, который идёт шаг за шагом, пока монтаж уже показывают: например, падение предметов.
use super::{Material, Timeline, VisualContent};
use crate::time::MediaTime;
use std::fmt::Debug;

/// Докуда дошёл расчёт. Отвечает сразу: спрашивающий как раз и решает, стоит ли ждать.
pub trait Reckoning: Debug + Send + Sync {
    fn is_done_until(&self, at: MediaTime) -> bool;
}

impl Timeline {
    /// Известно ли всё, что рисуется до момента `at`. Вложенный монтаж нужен весь: каким его куском покажут клип,
    /// решают скорость и обрезка.
    pub(crate) fn is_known_until(&self, at: MediaTime) -> bool {
        let own = self.reckoning.as_ref();
        if own.is_some_and(|own| !own.is_done_until(at)) {
            return false;
        }
        let clips = self.visual_tracks.iter().flat_map(|track| &track.clips);
        clips
            .filter(|clip| clip.range.start < at)
            .filter_map(|clip| match &clip.content {
                VisualContent::Media(segment) => Some(&segment.material),
                _ => None,
            })
            .all(|material| match material {
                Material::Montage(inner) => inner.is_known_until(inner.duration),
                Material::File(_) | Material::Silence => true,
            })
    }
}
