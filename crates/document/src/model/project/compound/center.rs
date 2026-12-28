//! Точка вращения в середине графики, титра и плашки остаётся в середине, когда меняется то, что внутри.
//!
//! Место точки хранится числом, а середина зависит от содержимого: имя стало длиннее, и она уехала. Точку,
//! которую поставили рукой в другое место, никто не трогает.
use super::{Clip, ClipContent, Look, Project, SequenceId, Track};
use crate::model::{
    ids::{ClipId, CompoundId},
    knowledge::Knowledge,
    mask::MaskVector,
    project::{EditOutcome, Place, writing::Earlier},
    ruler,
    time::Time,
};

/// Ближе этого, в точках проекта, точка стоит в середине.
const IN_THE_MIDDLE: f32 = 0.5;

/// На столько, в точках проекта, середина дрожит от одного округления: буквы меряют заново после каждой правки. Двигать из-за
/// этого точку вращения — значит записать перемену, которой никто не делал.
const TREMOR: f32 = 1e-3;

impl Project {
    /// `before` — документ до правки. На экране при этом ничего не сдвигается.
    pub(crate) fn keep_centered(&mut self, before: &Self, knowledge: &Knowledge) -> EditOutcome {
        let mut outcome = EditOutcome::Unchanged;
        // От вложенных к наружным: повёрнутая или сжатая деталь стоит на своей точке, и от неё зависит середина того, что снаружи.
        let inner = self.innermost_first().into_iter();
        let sequences = inner.map(SequenceId::Compound).chain([SequenceId::Root]);
        for sequence in sequences {
            let moved = self.moved_centers(sequence, before, knowledge);
            if moved.is_empty() {
                continue;
            }
            let done = self.in_sequence(sequence, |project| {
                for (clip, pivot) in moved {
                    let start = project.clip(clip).map(Clip::start).unwrap_or_default();
                    // Запертая дорожка бережёт клип от руки, и здесь его тоже не трогают.
                    if project
                        .set_clip_pivot(clip, pivot, start, knowledge)
                        .is_ok()
                    {
                        outcome = EditOutcome::Changed;
                    }
                }
            });
            debug_assert!(done.is_ok(), "монтаж только что перечислен");
            // Середина основы могла встать туда, где клип вида и стоял: тогда своего у вида больше нет.
            if let SequenceId::Compound(compound) = sequence {
                self.settle_looks(compound);
            }
        }
        if self.keep_look_centered(before, knowledge) == EditOutcome::Changed {
            outcome = EditOutcome::Changed;
        }
        outcome
    }

    /// То же для слияния, где правили сразу во многих местах: и основы, и каждый вид, который поменялся с `base`. `side` — одна
    /// из двух правок: чью середину держали в ней, та и остаётся серединой.
    pub(in crate::model::project) fn keep_merged_centers(
        &mut self,
        side: &Self,
        base: &Self,
        knowledge: &Knowledge,
    ) {
        self.keep_centered(side, knowledge);
        let looks = side.compounds().iter().flat_map(|compound| {
            let was = base.compound(compound.id());
            let own = compound.looks().iter().skip(1);
            let changed =
                own.filter(move |look| was.and_then(|was| was.own_look(look.id())) != Some(look));
            changed.map(|look| Place {
                look: Some(look.id()),
                ..Place::of(SequenceId::Compound(compound.id()))
            })
        });
        for place in looks.collect::<Vec<Place>>() {
            let mut side = side.clone();
            // Вид, который другой тем временем убрал, центрировать незачем.
            if self.stand_at(place).is_ok() && side.stand_at(place).is_ok() {
                self.keep_look_centered(&side, knowledge);
            }
            self.stand_back();
        }
    }

    /// То же в открытом виде графики: середины там свои.
    fn keep_look_centered(&mut self, before: &Self, knowledge: &Knowledge) -> EditOutcome {
        let sequence = self.open_sequence();
        let look = self.worn_look().map(Look::id);
        let Some(look) = look.filter(|_| before.open_sequence() == sequence) else {
            return EditOutcome::Unchanged;
        };
        let (mut seen, before) = (self.dressed_in(look), before.dressed_in(look));
        let moved = seen.moved_centers(sequence, &before, knowledge);
        for (clip, pivot) in &moved {
            let start = seen.clip(*clip).map(Clip::start).unwrap_or_default();
            // Запертая дорожка бережёт клип от руки, и здесь его тоже не трогают.
            let _ = seen.set_clip_pivot(*clip, *pivot, start, knowledge);
        }
        self.keep_look(look, &seen);
        EditOutcome::of(!moved.is_empty())
    }

    /// Клипы монтажа, у которых середина уехала из-под точки вращения, и где она теперь.
    fn moved_centers(
        &self,
        sequence: SequenceId,
        before: &Self,
        knowledge: &Knowledge,
    ) -> Vec<(ClipId, MaskVector)> {
        let (Some(now), Some(then)) = (self.montage(sequence), before.montage(sequence)) else {
            return Vec::new();
        };
        let same = now.tracks() == then.tracks();
        let earlier = Earlier::new(then.tracks());
        now.placed_clips()
            .filter_map(|(row, place, clip)| {
                // Плашка меняется от чужих букв, а титр — только от своих.
                let hugs = clip.shape().is_some_and(|shape| !shape.wraps().is_empty());
                let is_title = matches!(clip.content(), ClipContent::Text { .. });
                if clip.compound().is_none() && (same || !(hugs || is_title)) {
                    return None;
                }
                let old = earlier.clip(row, place, clip)?;
                let pivot = clip.style().pivot;
                let is_touched = pivot != old.style().pivot;
                let may_move = clip.compound().map_or_else(
                    || hugs || is_title && clip != old,
                    |inside| {
                        clip.outside() != old.outside() || !self.shares_content(before, inside)
                    },
                );
                if is_touched || !may_move {
                    return None;
                }
                let was = before.middle_of(then.tracks(), old, knowledge)?;
                let is = self.middle_of(now.tracks(), clip, knowledge)?;
                let is_centered = pivot.minus(was).length() < IN_THE_MIDDLE;
                (is_centered && is.minus(was).length() > TREMOR).then_some((clip.id(), is))
            })
            .collect()
    }

    fn middle_of(
        &self,
        tracks: &[Track],
        clip: &Clip,
        knowledge: &Knowledge,
    ) -> Option<MaskVector> {
        let at = Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 2);
        let area = match clip.compound() {
            Some(inside) if self.is_graphic(inside) => {
                ruler::graphic_area(self, clip, at, knowledge)
            }
            // Составной клип с видео вертится вокруг середины кадра, что бы в нём ни лежало.
            Some(_) => None,
            None => ruler::drawn_area(clip, at, &self.sights_among(tracks, clip, knowledge)),
        };
        area.map(|area| area.center)
    }

    /// Одинаково ли содержимое графики в обоих документах, вместе со всем, что вложено глубже.
    fn shares_content(&self, other: &Self, compound: CompoundId) -> bool {
        let sequence = SequenceId::Compound(compound);
        let shelves = [self, other].map(|project| project.compounds.shelf.get(&sequence));
        let is_same = match shelves {
            // Снимки делят закрытый монтаж, пока его не тронули.
            [Some(own), Some(others)] if own.is_same(others) => true,
            _ => {
                let tracks = [self, other].map(|project| {
                    let montage = project.montage(sequence);
                    montage.map(|montage| montage.tracks())
                });
                tracks[0] == tracks[1]
            }
        };
        // Составной клип сам себя не содержит, поэтому спуск кончается.
        is_same
            && self.montage(sequence).is_some_and(|montage| {
                let nested = montage.clips().filter_map(Clip::compound);
                nested
                    .into_iter()
                    .all(|inner| self.shares_content(other, inner))
            })
    }
}

#[cfg(test)]
#[path = "center_tests.rs"]
mod tests;
