//! Кто понадобится, чтобы нарисовать отрезок монтажа, и в какое своё время.
//!
//! Готовому файлу незачем сверять и досчитывать маски всего монтажа ради одной секунды. Но и секунде нужно больше, чем она сама: облако помнит всё с первой частицы, падающий
//! стукался обо всё с самого начала, а кадр составного клипа складывают из времени, которое ему оставили обрезка и скорость.
use super::{
    Material, MediaSegment, Plate, ShownTakes, Timeline, VeilNeed, VisualClip, VisualContent,
    VisualTrack, cutout::cutouts_of, spare_around,
};
use crate::time::{FrameRate, MediaRange, MediaTime};
use std::collections::HashSet;

/// Слышит о каждом нужном клипе: монтаж, где он стоит, сам клип и когда он там нужен. Об одном клипе говорят столько раз, сколько его показывают.
type Heard<'a, 'visit> = dyn FnMut(&'a Timeline, &'a VisualClip, MediaRange) + 'visit;

impl Timeline {
    /// То же, что [`takes_to_make`](Self::takes_to_make), но только ради отрезка `span`, если показать его с частотой `rate`: у файла она бывает своя.
    pub fn takes_within(&self, span: MediaRange, rate: FrameRate) -> Vec<ShownTakes> {
        let mut found = Vec::new();
        self.each_needed_by(span, rate.frame_start(1), &mut |montage, clip, needed| {
            let Some(segment) = clip.filmed() else {
                return;
            };
            let part = segment.part_shown(clip.range.start, needed);
            for takes in cutouts_of(clip) {
                ShownTakes::note(&mut found, takes, part, montage.frame_rate);
            }
        });
        found
    }

    /// То же, что [`veils_to_make`](Self::veils_to_make), но только ради отрезка `span`. Накидка у поверхности одна на весь ролик, поэтому каждая здесь целиком.
    pub fn veils_within(&self, span: MediaRange, rate: FrameRate) -> Vec<VeilNeed> {
        let mut seen = HashSet::new();
        let mut needs = Vec::new();
        self.each_needed_by(span, rate.frame_start(1), &mut |_, clip, _| {
            if let Some(veil) = &clip.veil
                && seen.insert(clip.id)
            {
                needs.push(VeilNeed {
                    clip: clip.id,
                    veil: veil.clone(),
                });
            }
        });
        needs
    }

    /// `frame` — сколько времени этого монтажа проходит за один показанный кадр.
    fn each_needed_by<'a>(&'a self, span: MediaRange, frame: MediaTime, heard: &mut Heard<'a, '_>) {
        for track in &self.visual_tracks {
            self.needed_on(track, span, frame, heard);
        }
        // Расчёт падения помнит всё с начала: обо что стукались раньше, от того зависит и этот отрезок.
        let past = MediaRange::new(MediaTime::ZERO, span.end);
        for track in &self.felt_tracks {
            self.needed_on(track, past, frame, heard);
        }
    }

    fn needed_on<'a>(
        &'a self,
        track: &'a VisualTrack,
        span: MediaRange,
        frame: MediaTime,
        heard: &mut Heard<'a, '_>,
    ) {
        for clip in &track.clips {
            if let Some(seen) = track.seen_range(clip).common_with(span) {
                self.needed_by(clip, seen, frame, heard);
            }
        }
    }

    /// `seen` — когда клип видно.
    fn needed_by<'a>(
        &'a self,
        clip: &'a VisualClip,
        seen: MediaRange,
        frame: MediaTime,
        heard: &mut Heard<'a, '_>,
    ) {
        // Запас тот же, что у всего монтажа, а у редких кадров больше: кадр складывают из всего, что за него прошло, и край ещё успокаивают по соседям.
        let neighbours = self.frame_rate.frame_start(2);
        let spare = spare_around(self.frame_rate).max(frame.saturating_add(neighbours));
        let mut needed = MediaRange::new(
            seen.start.saturating_sub(spare).max(MediaTime::ZERO),
            seen.end.saturating_add(spare),
        );
        if let VisualContent::Dust(dust) = &clip.content {
            // Обо что частицы бились и откуда вылетели, облако помнит с первой.
            needed.start = needed.start.min(clip.range.start);
            for track in dust.neighbours().all() {
                self.needed_on(track, needed, frame, heard);
            }
        }
        heard(self, clip, needed);
        for track in clip.matte.iter().flat_map(|matte| &matte.tracks) {
            self.needed_on(track, needed, frame, heard);
        }
        let Some(segment) = clip.filmed() else {
            return;
        };
        if let Material::Montage(inner) = &segment.material
            && let Some(within) = inner.shown_through((clip, segment), needed)
        {
            let offset = seen.start.saturating_sub(clip.range.start);
            let usual = inner.frame_rate.frame_start(1);
            inner.each_needed_by(within, segment.frame_inside(offset, frame, usual), heard);
        }
    }
}

impl VisualClip {
    /// Что он показывает из файла или другого монтажа, сам или одним силуэтом.
    fn filmed(&self) -> Option<&MediaSegment> {
        match &self.content {
            VisualContent::Media(segment) | VisualContent::Plate(Plate { segment, .. }) => {
                Some(segment)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "needed_tests.rs"]
mod tests;
