//! Монтаж по тексту: вырезать сказанное, не тронув музыку, и вернуть вырезанное на место.
//!
//! Вырезанное нигде не записано: это материал, которого не хватает между двумя соседними
//! кусками одного файла. Поэтому вернуть его можно и после обычного лезвия, и после того, как
//! проект закрыли и открыли снова.
use super::{
    Clip, ClipContent, ClipEdge, ClipMotion, ClipOpError, EditOutcome, LinkPolicy, Project,
};
use crate::model::{
    ids::{ClipId, TrackId},
    knowledge::Knowledge,
    text::TextEdit,
    time::{Time, TimeRange},
};
use std::{collections::HashMap, ops::Range};

/// Что стало с субтитрами, из-под которых вырезали время.
#[derive(Debug, Default)]
pub(super) struct ShortenedCaptions {
    /// Остались без вырезанных слов и уже стоят на своих местах.
    pub(super) kept: Vec<ClipId>,
    /// Лишились всех слов.
    pub(super) gone: Vec<ClipId>,
}

/// Вырезанное место между двумя соседними кусками одного материала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutPlace {
    /// Кусок перед вырезанным местом.
    pub before: ClipId,
    /// Какую часть вырезанного вернуть. Время идёт от конца `before` с его скоростью.
    pub from: Time,
    pub to: Time,
}

impl Clip {
    /// Сколько времени монтажа вырезано между этим клипом и следующим, если это куски одного
    /// материала: ноль — они просто разрезаны. `None` — это разные клипы или вернуть вырезанное
    /// нельзя: скорость кусков разная, меняется по ходу, или материал идёт назад.
    pub fn cut_before(&self, next: &Self) -> Option<Time> {
        let is_same_material = match (&self.content, &next.content) {
            (ClipContent::Media(one), ClipContent::Media(other)) => one == other,
            (ClipContent::Compound(one), ClipContent::Compound(other)) => one == other,
            _ => false,
        };
        let is_forward = |clip: &Self| clip.motion() == ClipMotion::Forward;
        let fits = is_same_material
            && self.stream == next.stream
            && self.end() == next.start()
            && is_forward(self)
            && is_forward(next)
            && self.speed().constant().is_some()
            && self.speed() == next.speed();
        if !fits {
            return None;
        }
        let missing = next.source_range().start().ticks() - self.source_range().end().ticks();
        let missing = Time::from_ticks(missing);
        (!missing.is_negative()).then(|| self.speed().length_between(Time::ZERO, missing))
    }

    /// Продолжает ли `next` этот клип так, что шва между ними не видно и не слышно.
    fn flows_into(&self, next: &Self) -> bool {
        let mut same = next.clone();
        same.id = self.id;
        same.link = self.link;
        same.timeline = self.timeline;
        same.source_start = self.source_start;
        same.fades = self.fades;
        same.motions = self.motions.clone();
        // Шов без ключей, а без ключей и отметки краёв ничего не значат.
        same.ends = self.ends;
        self.cut_before(next) == Some(Time::ZERO)
            && self.fades().fade_out() == Time::ZERO
            && next.fades().fade_in() == Time::ZERO
            && self.motions.flow_into(&next.motions, self.duration())
            // Ключи считаются от начала клипа: склеенные, они встали бы не на свои места.
            && !self.is_animated()
            && same == *self
    }

    /// Убирает из субтитра слова, которые вырезаны, и время, за которое их говорили.
    /// `Unchanged` — слов не осталось: такой субтитр пора удалить.
    fn cut_words_out(&mut self, range: TimeRange) -> Result<EditOutcome, ClipOpError> {
        let local = |at: Time| self.local_time(at.clamp(self.start(), self.end()));
        let (from, to) = (local(range.start()), local(range.end()));
        let Some(presentation) = self.text_presentation() else {
            return Err(ClipOpError::TextContentExpected);
        };
        let words = presentation.words().as_slice();
        let is_cut = |start: Time, end: Time| {
            let middle = start.ticks().midpoint(end.ticks());
            from.ticks() <= middle && middle < to.ticks()
        };
        let cut: Vec<Range<usize>> = words
            .iter()
            .enumerate()
            .filter(|(_, word)| is_cut(word.start, word.end))
            // Вместе со словом уходит и пробел за ним.
            .map(|(index, word)| {
                let next = words.get(index + 1);
                word.text.start..next.map_or(word.text.end, |next| next.text.start)
            })
            .collect();
        if cut.len() == words.len() {
            return Ok(EditOutcome::Unchanged);
        }
        // С конца: места ещё не вырезанных слов при этом не сдвигаются.
        for range in cut.into_iter().rev() {
            let with = String::new();
            self.edit_text(TextEdit::Replace { range, with })?;
        }
        self.drop_trailing_space()?;
        let length = Time::from_ticks(self.duration().ticks() - (to.ticks() - from.ticks()));
        let start = self.start().min(range.start());
        if let Some(text) = &mut self.text_presentation {
            text.words_mut().close_gap(from, to);
        }
        self.timeline = TimeRange::new(start, Time::from_ticks(start.ticks() + length.ticks()))
            .map_err(|_| ClipOpError::TimelineOutOfRange)?;
        Ok(EditOutcome::Changed)
    }

    fn drop_trailing_space(&mut self) -> Result<(), ClipOpError> {
        let ClipContent::Text { text } = &self.content else {
            return Ok(());
        };
        let range = text.trim_end().len()..text.len();
        if !range.is_empty() {
            let with = String::new();
            self.edit_text(TextEdit::Replace { range, with })?;
        }
        Ok(())
    }
}

impl Project {
    /// Те из дорожек, чьи клипы не связаны ни с чем за пределами списка.
    pub(super) fn unattached_tracks(&self, tracks: &[TrackId]) -> Vec<TrackId> {
        let is_outside = |clip: ClipId| {
            let track = self.track_of_clip(clip);
            track.is_some_and(|track| !tracks.contains(&track.id()))
        };
        let is_unattached = |track: &TrackId| {
            let clips = self
                .track(*track)
                .into_iter()
                .flat_map(|track| track.clips());
            let mut partners = clips.flat_map(|clip| self.linked_partners(clip.id()));
            !partners.any(is_outside)
        };
        tracks.iter().copied().filter(is_unattached).collect()
    }

    /// Убирает вырезанные слова из субтитров, сделанных из речи. Разрезанный пополам, субтитр
    /// показал бы обе половины с полным текстом.
    pub(super) fn shorten_captions(
        &mut self,
        range: TimeRange,
        spared: &[TrackId],
        knowledge: &Knowledge,
    ) -> Result<ShortenedCaptions, ClipOpError> {
        let touched = self.free_clips(spared, |clip| {
            let knows_words =
                |text: &crate::model::text::TextPresentation| !text.words().is_empty();
            clip.is_caption()
                && clip.text_presentation().is_some_and(knows_words)
                && clip.start() < range.end()
                && range.start() < clip.end()
        });
        let mut captions = ShortenedCaptions::default();
        for clip in touched {
            match self.editable_clip_mut(clip)?.cut_words_out(range)? {
                EditOutcome::Changed => captions.kept.push(clip),
                EditOutcome::Unchanged => {
                    self.delete_clip(clip, knowledge)?;
                    captions.gone.push(clip);
                }
            }
        }
        for track in self.tracks_mut() {
            track.reorder_after_clip_geometry_change();
        }
        Ok(captions)
    }

    /// Возвращает вырезанное сразу в нескольких местах.
    pub(crate) fn restore_cuts(
        &mut self,
        mut places: Vec<CutPlace>,
        spared: &[TrackId],
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        // С конца: возвращённое склеивается с куском после себя, а тот мог бы быть назван
        // в следующем месте.
        places.sort_by_key(|place| self.clip(place.before).map(Clip::start));
        let mut outcome = EditOutcome::Unchanged;
        for place in places.into_iter().rev() {
            outcome = self.restore_cut(place, spared, knowledge)?;
        }
        Ok(outcome)
    }

    /// Возвращает вырезанное: раздвигает монтаж и показывает недостающий материал снова.
    ///
    /// Вместе с названным клипом возвращаются его пары и все, у кого в этом месте вырезано
    /// столько же: вторая камера, отдельный звук. Дорожки `spared` не двигаются, если только из
    /// них не вырезали то же самое.
    pub(crate) fn restore_cut(
        &mut self,
        place: CutPlace,
        spared: &[TrackId],
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let transitions = self.remembered_transitions();
        let mut spared = self.unattached_tracks(spared);
        self.editable_track_of(place.before)?;
        let seam = self
            .clip(place.before)
            .ok_or(ClipOpError::ClipNotFound)?
            .end();
        let missing = self
            .cut_after(place.before)
            .ok_or(ClipOpError::NothingCutHere)?;
        let (from, to) = (place.from.max(Time::ZERO), place.to.min(missing));
        if from >= to {
            return Err(ClipOpError::NothingCutHere);
        }
        // Если пощадить дорожку, которую резали вместе с остальными, она разойдётся с ними.
        spared.retain(|track| {
            let mut parts = self
                .cut_together(place.before, seam, missing, &[])
                .into_iter();
            !parts.any(|part| {
                self.track_of_clip(part)
                    .is_some_and(|own| own.id() == *track)
            })
        });
        let parts = self.cut_together(place.before, seam, missing, &spared);
        let later = self.free_clips(&spared, |clip| clip.start() >= seam);
        let mut moved = parts.iter().chain(&later);
        if moved.any(|clip| self.has_locked_partner(*clip)) {
            return Err(ClipOpError::LinkedTrackLocked);
        }
        let all_by = |clips: &[ClipId], by: Time| -> HashMap<ClipId, i64> {
            clips.iter().map(|clip| (*clip, by.ticks())).collect()
        };
        let after_seam = |by: Time| Time::from_ticks(seam.ticks() + by.ticks());
        self.shift_clips(&all_by(&later, to))?;
        for part in &parts {
            self.trim_clip(*part, ClipEdge::End, after_seam(to))?;
        }
        let mut returned = parts.clone();
        if from > Time::ZERO {
            // Начало вырезанного не нужно: возвращённое становится отдельным куском.
            returned = self.split_anywhere(&parts, after_seam(from), LinkPolicy::PreserveLinks)?;
            for part in &parts {
                self.trim_clip(*part, ClipEdge::End, seam)?;
            }
            let back = Time::from_ticks(-from.ticks());
            let moving: Vec<ClipId> = returned.iter().chain(&later).copied().collect();
            self.shift_clips(&all_by(&moving, back))?;
        }
        self.join_seamless(&returned, knowledge)?;
        self.revive_transitions(&transitions);
        Ok(EditOutcome::Changed)
    }

    /// Сколько вырезано сразу за клипом. Ноль не считается: там просто разрез.
    pub fn cut_after(&self, clip: ClipId) -> Option<Time> {
        let next = self.next_clip(clip)?;
        let missing = self.clip(clip)?.cut_before(next)?;
        (missing > Time::ZERO).then_some(missing)
    }

    fn next_clip(&self, clip: ClipId) -> Option<&Clip> {
        let end = self.clip(clip)?.end();
        let mut clips = self.track_of_clip(clip)?.clips().iter();
        clips.find(|next| next.start() == end)
    }

    /// Куски, которые кончаются в точке `seam` и должны вернуть вырезанное вместе с `clip`.
    fn cut_together(
        &self,
        clip: ClipId,
        seam: Time,
        missing: Time,
        spared: &[TrackId],
    ) -> Vec<ClipId> {
        let named = self.with_partners(&[clip], LinkPolicy::PreserveLinks);
        let frame = self.settings.frame_rate().frame_duration();
        let is_same_cut = |other: Time| (other.ticks() - missing.ticks()).abs() <= frame.ticks();
        let ending = self.free_clips(spared, |other| other.end() == seam && other.has_material());
        let returns = |other: &ClipId| {
            if named.contains(other) {
                return true;
            }
            // Чужая пара возвращается только вся: иначе её звук отстанет от картинки.
            let pair = self.with_partners(&[*other], LinkPolicy::PreserveLinks);
            pair.iter().all(|part| ending.contains(part))
                && pair
                    .iter()
                    .any(|part| self.cut_after(*part).is_some_and(is_same_cut))
        };
        ending.iter().copied().filter(returns).collect()
    }

    /// Склеивает куски с их продолжением, если шва больше нет. Связанные склеиваются только все
    /// вместе: иначе у картинки и её звука оказались бы разные края.
    fn join_seamless(
        &mut self,
        clips: &[ClipId],
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        // Склеенное вместе со своей парой второй раз не трогаем: дальше за ним может стоять
        // разрез, который сделал сам пользователь.
        let mut joined: Vec<ClipId> = Vec::new();
        for clip in clips {
            if self.clip(*clip).is_none() || joined.contains(clip) {
                continue;
            }
            let mut pairs = Vec::new();
            for left in self.with_partners(&[*clip], LinkPolicy::PreserveLinks) {
                let flows = self.next_clip(left).filter(|next| {
                    let left = self.clip(left);
                    left.is_some_and(|left| left.flows_into(next))
                });
                pairs.push((left, flows.map(Clip::id)));
            }
            let rights: Vec<ClipId> = pairs.iter().filter_map(|(_, right)| *right).collect();
            let partners = rights.first().map(|right| {
                let clips = self.with_partners(&[*right], LinkPolicy::PreserveLinks);
                clips.len()
            });
            // Пара слева обязана перейти ровно в пару справа.
            if rights.len() != pairs.len() || partners != Some(pairs.len()) {
                continue;
            }
            for (left, right) in pairs {
                if let Some(right) = right {
                    self.join(left, right, knowledge)?;
                    joined.push(left);
                }
            }
        }
        Ok(())
    }

    fn join(
        &mut self,
        left: ClipId,
        right: ClipId,
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        let next = self.clip(right).ok_or(ClipOpError::ClipNotFound)?;
        let (end, fade_out) = (next.end(), next.fades().fade_out());
        let motions = next.motions.clone();
        self.hand_over_end(right, left);
        self.delete_clip(right, knowledge)?;
        self.trim_clip(left, ClipEdge::End, end)?;
        let clip = self.editable_clip_mut(left)?;
        clip.fades = super::ClipFades::new(clip.fades().fade_in(), fade_out);
        clip.motions.end_like(&motions);
        Ok(())
    }
}

#[cfg(test)]
#[path = "speech_edit_tests.rs"]
mod tests;
