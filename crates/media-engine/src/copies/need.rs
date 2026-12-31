//! Какие куски копий нужны монтажу и какой делать следующим.
use super::{CopyLook, CopyPart, CopyShelf};
use crate::{
    time::{MediaRange, MediaTime},
    timeline::{Material, MediaSegment, Timeline, VisualContent},
};
use std::collections::HashSet;

/// Куски, которых ждёт один клип.
#[derive(Clone, Debug, PartialEq)]
pub struct CopyNeed<L> {
    /// Номер клипа. У содержимого составного клипа — свой.
    pub clip: u64,
    pub parts: Vec<CopyPart<L>>,
    /// Где в открытом монтаже это видно: ближнее к плейхеду нужнее.
    pub shown: MediaRange,
}

impl Timeline {
    /// Куски файлов, копии которых ждут клипы, вместе с содержимым составных клипов. `span` — какой отрезок монтажа
    /// покажут, `wanted` — какую копию просит клип.
    pub(crate) fn footage_to_copy<L: CopyLook>(
        &self,
        span: MediaRange,
        wanted: &dyn Fn(&MediaSegment) -> Option<L>,
    ) -> Vec<CopyNeed<L>> {
        let mut needs = Vec::new();
        self.collect_copies(span, None, wanted, &mut HashSet::new(), &mut needs);
        needs
    }

    fn collect_copies<L: CopyLook>(
        &self,
        span: MediaRange,
        outer: Option<MediaRange>,
        wanted: &dyn Fn(&MediaSegment) -> Option<L>,
        seen: &mut HashSet<u64>,
        needs: &mut Vec<CopyNeed<L>>,
    ) {
        for track in self.drawn_tracks() {
            for clip in &track.clips {
                let VisualContent::Media(segment) = &clip.content else {
                    continue;
                };
                let shown = outer.unwrap_or(clip.range);
                match &segment.material {
                    // Один составной клип бывает показан много раз.
                    Material::Montage(inner) if seen.insert(clip.id) => {
                        let whole = MediaRange::new(MediaTime::ZERO, inner.duration);
                        inner.collect_copies(whole, Some(shown), wanted, seen, needs);
                    }
                    Material::Montage(_) | Material::Silence => {}
                    Material::File(source) => {
                        let Some(look) = wanted(segment) else {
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
                        // Смешению и смазу нужен и кадр, который идёт за последним. Остальным он лишний: из-за него
                        // делали бы ещё один кусок.
                        let after = i64::from(segment.frames.looks_around());
                        let end = visible
                            .end
                            .saturating_add(self.frame_rate.frame_start(after));
                        let [one, other] = [visible.start, end].map(|at| {
                            let at = segment.source_time(at.saturating_sub(clip.range.start));
                            at.max(MediaTime::ZERO)
                        });
                        let used = MediaRange::new(one.min(other), one.max(other));
                        needs.push(CopyNeed {
                            clip: clip.id,
                            parts: CopyPart::covering(source, look, used),
                            shown,
                        });
                    }
                }
            }
        }
    }
}

impl<L: CopyLook> CopyNeed<L> {
    /// Какие по счёту куски делать первыми. Плейхед стоит где-то внутри клипа: начинают с этого места, а потом возвращаются к началу.
    pub fn in_order(&self, position: MediaTime) -> impl Iterator<Item = usize> + use<L> {
        let length = self.shown.duration().ticks().max(1) as f64;
        let passed = position.saturating_sub(self.shown.start).ticks() as f64 / length;
        let place = (passed.clamp(0.0, 1.0) * self.parts.len() as f64) as usize;
        let place = place.min(self.parts.len());
        (place..self.parts.len()).chain(0..place)
    }
}

/// Как далеко от `position` то, что видно в отрезке `shown` монтажа. Ноль — прямо под ним.
pub fn away_from(position: MediaTime, shown: MediaRange) -> i64 {
    let before = shown.start.saturating_sub(position).ticks().max(0);
    before + position.saturating_sub(shown.end).ticks().max(0)
}

impl<L: CopyLook> CopyShelf<L> {
    /// Какая доля копии клипа готова.
    pub fn share(&self, need: &CopyNeed<L>) -> f32 {
        let ready = need.parts.iter().filter(|part| self.has(part)).count();
        ready as f32 / need.parts.len().max(1) as f32
    }

    /// Куска нет, а сделать его есть из чего: исходник на месте.
    pub fn is_missing(&self, part: &CopyPart<L>) -> bool {
        self.folder_of(part).is_some() && !self.has(part)
    }

    /// Следующий кусок работы: чего не хватает клипу, который ближе к `position`. Внутри клипа первым идёт кусок
    /// под `position`. `can_make` — можно ли делать этот кусок сейчас: с файлом бывает не выйдет, а то, из чего
    /// копию делают, бывает ещё не готово.
    pub fn lacking(
        &self,
        needs: &[CopyNeed<L>],
        position: MediaTime,
        can_make: impl Fn(&CopyPart<L>) -> bool,
    ) -> Option<CopyPart<L>> {
        let mut order: Vec<&CopyNeed<L>> = needs.iter().collect();
        order.sort_by_key(|need| away_from(position, need.shown));
        order.into_iter().find_map(|need| {
            let mut parts = need.in_order(position).map(|place| &need.parts[place]);
            parts
                .find(|part| can_make(part) && self.is_missing(part))
                .cloned()
        })
    }
}
