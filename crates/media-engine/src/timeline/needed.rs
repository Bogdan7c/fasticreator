//! Какие клипы и какое их время понадобится, чтобы нарисовать эти кадры монтажа.
//!
//! Готовому файлу незачем сверять и досчитывать маски всего монтажа ради одной секунды. Но и секунде нужно больше, чем она сама: облако помнит всё с первой частицы, падающий
//! стукался обо всё с самого начала, а кадр составного клипа складывают из времени, которое ему оставили обрезка и скорость.
use super::{
    Material, MediaSegment, Plate, ShownTakes, Timeline, VeilNeed, VisualClip, VisualContent,
    VisualTrack,
    cutout::cutouts_of,
    shots::{Shot, Shots},
    spare_around,
};
use crate::time::{Frames, MediaRange, MediaTime};
use std::collections::HashSet;

/// Слышит о каждом нужном клипе: монтаж, где он стоит, сам клип и когда он там нужен. Об одном клипе говорят столько раз, сколько его показывают.
type Heard<'a> = dyn FnMut(&Timeline, &VisualClip, MediaRange) + 'a;

impl Timeline {
    /// То же, что [`takes_to_make`](Self::takes_to_make), но только ради этих кадров.
    pub fn takes_for(&self, frames: &Frames) -> Vec<ShownTakes> {
        let mut found = Vec::new();
        self.each_needed(frames, &mut |montage, clip, needed| {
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

    /// То же, что [`veils_to_make`](Self::veils_to_make), но только ради этих кадров. Накидка у поверхности одна на весь ролик, поэтому каждая здесь целиком.
    pub fn veils_for(&self, frames: &Frames) -> Vec<VeilNeed> {
        let mut seen = HashSet::new();
        let mut needs = Vec::new();
        self.each_needed(frames, &mut |_, clip, _| {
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

    fn each_needed(&self, frames: &Frames, heard: &mut Heard<'_>) {
        let numbers = frames.numbers();
        let [first, next] = [0, 1].map(|step| frames.moment(numbers.start + step));
        let frame = next.saturating_sub(first);
        let shot = |number| Shot {
            at: frames.moment(number),
            frame,
        };
        if let Some(shots) = Shots::of(numbers, &shot) {
            self.each_needed_in(&shots, heard);
        }
    }

    fn each_needed_in(&self, shots: &Shots<'_>, heard: &mut Heard<'_>) {
        for track in &self.visual_tracks {
            self.needed_on(track, shots, heard);
        }
        if self.felt_tracks.is_empty() {
            return;
        }
        // Расчёт падения помнит всё с начала: обо что стукались раньше, от того зависит и этот отрезок.
        let past = MediaRange::new(MediaTime::ZERO, shots.span().end);
        through(past, shots, &mut |shots| {
            for track in &self.felt_tracks {
                self.needed_on(track, shots, heard);
            }
        });
    }

    fn needed_on(&self, track: &VisualTrack, shots: &Shots<'_>, heard: &mut Heard<'_>) {
        for clip in &track.clips {
            if let Some(shots) = shots.within(track.seen_range(clip)) {
                self.needed_by(clip, &shots, heard);
            }
        }
    }

    /// `shots` — миги, в которые клип видно.
    fn needed_by(&self, clip: &VisualClip, shots: &Shots<'_>, heard: &mut Heard<'_>) {
        let ends = shots.ends();
        let frame = ends[0].frame.max(ends[1].frame);
        // Запас тот же, что у всего монтажа, а у редких кадров больше: кадр складывают из всего, что за него прошло, и край ещё успокаивают по соседям.
        let neighbours = self.frame_rate.frame_start(2);
        let spare = spare_around(self.frame_rate).max(frame.saturating_add(neighbours));
        let [first, last] = ends.map(|shot| clip.exposed(shot));
        let seen = first.joined_with(last);
        let mut needed = MediaRange::new(
            seen.start.saturating_sub(spare).max(MediaTime::ZERO),
            seen.end.saturating_add(spare),
        );
        if let VisualContent::Dust(dust) = &clip.content {
            // Обо что частицы бились и откуда вылетели, облако помнит с первой.
            needed.start = needed.start.min(clip.range.start);
            through(needed, shots, &mut |shots| {
                for track in dust.neighbours().all() {
                    self.needed_on(track, shots, heard);
                }
            });
        }
        heard(self, clip, needed);
        for track in clip.matte.iter().flat_map(|matte| &matte.tracks) {
            self.needed_on(track, shots, heard);
        }
        let Some(segment) = clip.filmed() else {
            return;
        };
        if let Material::Montage(inner) = &segment.material {
            shots.each_inside(clip, (segment, inner), &mut |shots| {
                inner.each_needed_in(shots, heard);
            });
        }
    }
}

/// Все миги отрезка, а не только кадры: считают по шагам, и между кадрами тоже. Кадр длится столько же, сколько у `shots`.
fn through(span: MediaRange, shots: &Shots<'_>, visit: &mut dyn FnMut(&Shots<'_>)) {
    let [_, Shot { frame, .. }] = shots.ends();
    let every = |tick| Shot {
        at: MediaTime::from_ticks(tick),
        frame,
    };
    if let Some(all) = Shots::of(span.start.ticks()..span.end.ticks(), &every) {
        visit(&all);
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
