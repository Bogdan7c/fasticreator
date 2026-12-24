//! Какие куски файлов надо вычистить монтажу.
use super::{CleanPart, CleanShelf, NoiseLook};
use crate::{
    time::{MediaRange, MediaTime},
    timeline::{Material, Timeline, VisualContent},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

/// Чистка картинки клипа.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseCleaning {
    /// Где лежит чистый материал и как его чистили.
    pub shelf: CleanShelf,
    /// Сколько от чистого взять, в процентах: остальное — оригинал со своим зерном.
    pub percent: u8,
}

/// То же без полки: чем один вычищенный материал отличается от другого.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CleanMark {
    pub look: NoiseLook,
    pub percent: u8,
}

impl NoiseCleaning {
    pub const fn mark(&self) -> CleanMark {
        CleanMark {
            look: self.shelf.look(),
            percent: self.percent,
        }
    }

    /// Чистка по её описанию.
    pub fn marked(shelf: &CleanShelf, mark: CleanMark) -> Self {
        Self {
            shelf: shelf.with_look(mark.look),
            percent: mark.percent,
        }
    }

    /// Готов ли весь материал отрезка `used`.
    pub(crate) fn is_ready(&self, file: &Path, used: MediaRange) -> bool {
        let parts = CleanPart::covering(file, self.shelf.look(), used);
        parts.iter().all(|part| self.shelf.has(part))
    }
}

/// Куски, которых ждёт один клип.
#[derive(Clone, Debug, PartialEq)]
pub struct CleanNeed {
    /// Номер клипа. У содержимого составного клипа — свой.
    pub clip: u64,
    pub parts: Vec<CleanPart>,
    /// Где в открытом монтаже это видно: ближнее к плейхеду нужнее.
    pub shown: MediaRange,
}

impl Timeline {
    /// Куски файлов, которые ждут клипы с чисткой, вместе с содержимым составных клипов. `span` — какой отрезок
    /// монтажа покажут.
    pub fn footage_to_clean(&self, span: MediaRange) -> Vec<CleanNeed> {
        let mut needs = Vec::new();
        self.collect_noisy(span, None, &mut HashSet::new(), &mut needs);
        needs
    }

    fn collect_noisy(
        &self,
        span: MediaRange,
        outer: Option<MediaRange>,
        seen: &mut HashSet<u64>,
        needs: &mut Vec<CleanNeed>,
    ) {
        for track in &self.visual_tracks {
            for clip in &track.clips {
                let VisualContent::Media(segment) = &clip.content else {
                    continue;
                };
                let shown = outer.unwrap_or(clip.range);
                match &segment.material {
                    // Один составной клип бывает показан много раз.
                    Material::Montage(inner) if seen.insert(clip.id) => {
                        let whole = MediaRange::new(MediaTime::ZERO, inner.duration);
                        inner.collect_noisy(whole, Some(shown), seen, needs);
                    }
                    Material::Montage(_) => {}
                    Material::File(source) => {
                        let Some(noise) = segment.cleaning() else {
                            continue;
                        };
                        let visible = track.seen_range(clip);
                        let visible = MediaRange::new(
                            visible.start.max(span.start),
                            visible.end.min(span.end),
                        );
                        if visible.start >= visible.end || !seen.insert(clip.id) {
                            continue;
                        }
                        // Смешению и смазу нужен и кадр, который идёт за последним.
                        let end = visible.end.saturating_add(self.frame_rate.frame_start(1));
                        let [one, other] = [visible.start, end].map(|at| {
                            let at = segment.source_time(at.saturating_sub(clip.range.start));
                            at.max(MediaTime::ZERO)
                        });
                        let used = MediaRange::new(one.min(other), one.max(other));
                        needs.push(CleanNeed {
                            clip: clip.id,
                            parts: CleanPart::covering(source, noise.shelf.look(), used),
                            shown,
                        });
                    }
                }
            }
        }
    }
}

impl CleanShelf {
    /// Какая доля материала клипа готова.
    pub fn share(&self, need: &CleanNeed) -> f32 {
        let ready = need.parts.iter().filter(|part| self.has(part)).count();
        ready as f32 / need.parts.len().max(1) as f32
    }

    /// Следующий кусок работы: чего не хватает клипу, который ближе к `position`. Внутри клипа первым идёт кусок
    /// под `position`. `is_hopeless` — о каких файлах уже известно, что с
    /// ними не выйдет.
    pub fn lacking(
        &self,
        needs: &[CleanNeed],
        position: MediaTime,
        is_hopeless: impl Fn(&Path) -> bool,
    ) -> Option<CleanPart> {
        let away = |shown: MediaRange| {
            let before = shown.start.saturating_sub(position).ticks().max(0);
            before + position.saturating_sub(shown.end).ticks().max(0)
        };
        let mut order: Vec<&CleanNeed> = needs.iter().collect();
        order.sort_by_key(|need| away(need.shown));
        order.into_iter().find_map(|need| {
            // Плейхед стоит где-то внутри клипа: чистить начинают с этого места, а потом возвращаются к началу.
            let length = need.shown.duration().ticks().max(1) as f64;
            let passed = position.saturating_sub(need.shown.start).ticks() as f64 / length;
            let place = (passed.clamp(0.0, 1.0) * need.parts.len() as f64) as usize;
            let (before, after) = need.parts.split_at(place.min(need.parts.len()));
            let mut parts = after.iter().chain(before);
            parts
                .find(|part| {
                    !is_hopeless(&part.source) && self.folder_of(part).is_some() && !self.has(part)
                })
                .cloned()
        })
    }
}
