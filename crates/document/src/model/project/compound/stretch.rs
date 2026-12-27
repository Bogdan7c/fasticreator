//! Растянутая графика: у копии другой длины своё содержимое той же длины.
//!
//! Появление и уход идут с прежней скоростью, а ждёт спокойная середина. Детали, которые стоят всю
//! середину, просто стоят дольше, и движение без конца (пульс, покачивание, ответ на звук) в них не
//! замирает. Останавливать время графики для этого не нужно: содержимое по-прежнему идёт тик в тик.
use super::{Clip, ClipContent, Compound, Project, SequenceId, Track};
use crate::model::{
    ids::{ClipId, CompoundId},
    keyframe::{RepeatedKeys, Retime},
    media::MediaKind,
    motion::Edge,
    project::{
        ClipEnds, ClipMotion, CompoundOpError, EditOutcome, EndLengths, editing::TrimmedContent,
        ends::Stretch,
    },
    settings::KeepEnds,
    time::{Time, TimeRange},
};

/// Кусок содержимого, на котором что-то происходит. Пустой — граница: здесь деталь появилась или пропала.
type Busy = (Time, Time);

impl Compound {
    /// Где кончается появление и начинается уход. `None` — это подсказывает само содержимое.
    pub const fn ends(&self) -> Option<EndLengths> {
        self.ends
    }
}

impl Clip {
    /// Длина собственного содержимого у растянутой или сжатой копии графики. `None` — длина общая.
    pub const fn content_length(&self) -> Option<Time> {
        self.content_length
    }
}

impl Project {
    /// Ставит отметки рукой. `None` возвращает их под содержимое.
    pub(crate) fn set_graphic_ends(
        &mut self,
        compound: CompoundId,
        ends: Option<EndLengths>,
    ) -> Result<EditOutcome, CompoundOpError> {
        let mut known = self.compounds.list.iter_mut();
        let entry = known
            .find(|entry| entry.id == compound)
            .ok_or(CompoundOpError::NotFound)?;
        if entry.ends == ends {
            return Ok(EditOutcome::Unchanged);
        }
        entry.ends = ends;
        Ok(EditOutcome::Changed)
    }

    /// Появление и уход графики. `None` — в ней нет покоя: движение идёт от начала до конца.
    pub fn graphic_ends(&self, compound: CompoundId) -> Option<EndLengths> {
        let known = self.compound(compound)?;
        let length = known.length();
        if let Some(placed) = known.ends() {
            return Some(placed.fitted(length));
        }
        let montage = self.montage(SequenceId::Compound(compound))?;
        let busy = self.busy_pieces(montage.tracks(), length);
        let (from, to) = longest_calm(busy, length)?;
        Some(EndLengths {
            entrance: from,
            exit: Time::from_ticks(length.ticks() - to.ticks()),
        })
    }

    fn busy_pieces(&self, tracks: &[Track], length: Time) -> Vec<Busy> {
        let shown = tracks.iter().filter(|track| track.visible());
        let clips = shown.flat_map(Track::clips).filter(|clip| clip.enabled());
        let mut busy = Vec::new();
        for clip in clips {
            let (start, end) = (clip.start(), clip.end());
            busy.extend([(start, start), (end, end)]);
            for motion in clip.motions().active() {
                match (motion.kind().place().edge(), motion.kind().length()) {
                    (Some(Edge::In), Some(long)) => busy.push((start, plus(start, long))),
                    (Some(Edge::Out), Some(long)) => busy.push((minus(end, long), end)),
                    // Движение без конца идёт и в середине: оно не появление и не уход.
                    _ => {}
                }
            }
            busy.extend(
                clip.moving_pieces()
                    .map(|(from, to)| (plus(start, from), plus(start, to))),
            );
            // У графики внутри графики свои края.
            if let Some(ends) = clip.compound().and_then(|inner| self.graphic_ends(inner)) {
                busy.push((start, plus(start, ends.entrance)));
                busy.push((minus(end, ends.exit), end));
            }
        }
        let within = |time: Time| time.clamp(Time::ZERO, length);
        busy.iter()
            .map(|(from, to)| (within(*from), within(*to)))
            .collect()
    }

    pub(in crate::model::project) fn trimmed_content(&self, clip: &Clip) -> TrimmedContent {
        if self.stretches_inside(clip) {
            TrimmedContent::Stretches
        } else {
            TrimmedContent::IsCut
        }
    }

    /// Меняет ли клип длину вместе со своим содержимым: это графика, показанная целиком, и её края
    /// просили беречь.
    pub fn stretches_inside(&self, clip: &Clip) -> bool {
        let ClipContent::Compound(compound) = clip.content else {
            return false;
        };
        let is_asked = match clip.ends {
            ClipEnds::Loose => false,
            ClipEnds::Kept(_) => true,
            ClipEnds::ByKind => self.settings.keep_ends() != KeepEnds::Nothing,
        };
        // Звук внутри так не растянуть: у него нет спокойной середины.
        let is_silent = self
            .compound(compound)
            .is_some_and(|known| !known.streams().has(MediaKind::Audio));
        is_asked
            && is_silent
            && clip.stream == MediaKind::Video
            && clip.motion == ClipMotion::Forward
            && self.is_graphic(compound)
            && self
                .shown_length_of(clip, compound)
                .is_some_and(|length| clip.shows_all_of(length))
            && self.graphic_ends(compound).is_some()
    }

    fn shown_length_of(&self, clip: &Clip, compound: CompoundId) -> Option<Time> {
        clip.content_length
            .or_else(|| self.compound(compound).map(Compound::length))
    }

    /// Даёт копии графики содержимое длиной с сам клип. Уже подогнанная копия не меняется.
    pub(in crate::model::project) fn fit_content(&mut self, id: ClipId) {
        let Some(clip) = self.clip(id) else {
            return;
        };
        let natural = clip.compound().and_then(|compound| self.compound(compound));
        let Some(natural) = natural.map(Compound::length) else {
            return;
        };
        let wanted = clip.source_after(Time::ZERO, clip.duration());
        let mut clips = self.tracks.iter_mut().flat_map(|track| &mut track.clips);
        if let Some(clip) = clips.find(|clip| clip.id == id) {
            clip.content_length = (wanted != natural).then_some(wanted);
        }
    }

    /// Раскладывает открытое содержимое графики на длину `length`.
    pub(super) fn refit(&mut self, compound: CompoundId, length: Time) {
        let natural = self.compound(compound).map(Compound::length);
        let (Some(natural), Some(ends)) = (natural, self.graphic_ends(compound)) else {
            return;
        };
        if natural == length || length <= Time::ZERO {
            return;
        }
        let stretch = Stretch::new(ends, natural, length);
        // Вложенная графика, показанная целиком, раскладывается вслед за своим клипом.
        let nested: Vec<ClipId> = self
            .tracks
            .iter()
            .flat_map(Track::clips)
            .filter(|clip| self.stretches_inside(clip))
            .map(Clip::id)
            .collect();
        for track in &mut self.tracks {
            for clip in &mut track.clips {
                clip.lay_along(&stretch);
            }
            track.reorder_after_clip_geometry_change();
        }
        for clip in nested {
            self.fit_content(clip);
        }
        self.remove_invalid_transitions();
    }

    /// Момент общего содержимого графики, который копия показывает в свой момент `at`.
    pub fn shared_moment(&self, clip: &Clip, at: Time) -> Time {
        let own = clip.source_time_at(at);
        let (Some(length), Some(compound)) = (clip.content_length, clip.compound()) else {
            return own;
        };
        let natural = self.compound(compound).map(Compound::length);
        match natural.zip(self.graphic_ends(compound)) {
            // Обратный перевод — тот же, но от длины копии к общей. Края у копии могли ужаться.
            Some((natural, ends)) => Stretch::new(ends, natural, length).undone().moved(own),
            None => own,
        }
    }
}

impl Clip {
    /// Отрезки в шкале клипа, на которых его ручки меняются сами. Повтор идёт до конца клипа, и краёв у
    /// него нет.
    fn moving_pieces(&self) -> impl Iterator<Item = Busy> + '_ {
        let tracks = self.animated_parameters().into_iter();
        let tracks = tracks.filter_map(|parameter| {
            let track = self.keyframe_track(parameter)?;
            track.cycle().is_none().then_some(track)
        });
        tracks.flat_map(|track| {
            let moments: Vec<Time> = track.keys().iter().map(|key| key.at).collect();
            let moving = move |pair: &[Time]| {
                // Два одинаковых ключа подряд — покой между ними, даже если их поставили нарочно.
                let stands = track.value_at(pair[0]) == track.value_at(pair[1]);
                if stands {
                    vec![(pair[0], pair[0]), (pair[1], pair[1])]
                } else {
                    vec![(pair[0], pair[1])]
                }
            };
            moments.windows(2).flat_map(moving).collect::<Vec<_>>()
        })
    }

    /// Ставит клип и его ключи туда, куда их перевело растяжение монтажа.
    fn lay_along(&mut self, stretch: &Stretch) {
        let old = self.timeline;
        let (start, end) = (stretch.moved(old.start()), stretch.moved(old.end()));
        // Сжатый до нуля клип остался бы на дорожке, где его нельзя ни увидеть, ни посчитать.
        let end = end.max(Time::from_ticks(start.ticks().saturating_add(1)));
        self.timeline = TimeRange::assume(start, end);
        self.retime_animation(&Retime {
            moved: &|at| minus(stretch.moved(plus(old.start(), at)), start),
            repeated: RepeatedKeys::StayWithin(self.duration()),
        });
    }
}

/// Самый долгий покой между занятыми кусками. Из равных берётся первый.
fn longest_calm(mut busy: Vec<Busy>, length: Time) -> Option<(Time, Time)> {
    busy.extend([(Time::ZERO, Time::ZERO), (length, length)]);
    busy.sort_unstable();
    let mut longest: Option<(Time, Time)> = None;
    let mut done = Time::ZERO;
    for (from, to) in busy {
        let gap = from.ticks() - done.ticks();
        let best = longest.map_or(0, |(from, to)| to.ticks() - from.ticks());
        if gap > best {
            longest = Some((done, from));
        }
        done = done.max(to);
    }
    longest
}

fn plus(one: Time, other: Time) -> Time {
    Time::from_ticks(one.ticks().saturating_add(other.ticks()))
}

fn minus(one: Time, other: Time) -> Time {
    Time::from_ticks(one.ticks().saturating_sub(other.ticks()))
}

#[cfg(test)]
#[path = "stretch_tests.rs"]
mod tests;
