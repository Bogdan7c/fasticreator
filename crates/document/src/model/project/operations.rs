//! Монтажные операции над несколькими клипами сразу: удаление, обрезка до точки, закрытие дыр.
//!
//! Владелец правила о дыре — этот модуль. Интерфейс называет намерение ([`GapPolicy`]), а
//! кто и на сколько сдвинется, решает документ. Операция, не удавшаяся на половине, оставляет
//! документ изменённым частично, поэтому вызывается только через контроллер: он применяет
//! команду к копии.

use super::{
    Clip, ClipEdge, ClipOpError, LinkPolicy, Project, Track, speech_edit::ShortenedCaptions,
};
use crate::model::creative::Transition;
use crate::model::ids::{ClipId, LinkGroupId, TrackId};
use crate::model::knowledge::Knowledge;
use crate::model::shared::Shared;
use crate::model::time::{Time, TimeRange};
use std::collections::{HashMap, HashSet};

/// Что делать с пустым местом, которое осталось после правки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapPolicy {
    /// Оставить пустым: остальной монтаж стоит на месте.
    Keep,
    /// Сомкнуть главную дорожку, остальные оставить: так работает магнит.
    CloseOnMainTrack,
    /// Сомкнуть любую затронутую дорожку.
    Close,
}

impl GapPolicy {
    /// Политика по переключателю магнита главной дорожки.
    pub const fn of_magnet(enabled: bool) -> Self {
        if enabled {
            Self::CloseOnMainTrack
        } else {
            Self::Keep
        }
    }
}

/// Кусок времени дорожки, освобождённый правкой.
#[derive(Debug, Clone, Copy)]
struct Freed {
    track: TrackId,
    range: TimeRange,
}

impl Project {
    /// Удаляет клипы (со связью — вместе с их парами) и отдаёт всё, что исчезло.
    pub(crate) fn delete_clips(
        &mut self,
        clips: &[ClipId],
        gap: GapPolicy,
        links: LinkPolicy,
        knowledge: &Knowledge,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let clips = self.with_partners(clips, links);
        self.release_children_of(&clips, knowledge);
        let transitions = self.remembered_transitions();
        let mut freed = Vec::with_capacity(clips.len());
        for clip in &clips {
            let track = self.editable_track_of(*clip)?;
            let range = self.delete_clip(*clip, knowledge)?.timeline();
            freed.push(Freed { track, range });
        }
        self.close_freed(&freed, gap, links)?;
        self.revive_transitions(&transitions);
        Ok(clips)
    }

    /// Отрезает у клипов всё до точки `at` (край `Start`) или после неё (край `End`).
    ///
    /// Клипы, которых точка не касается, остаются как есть; если не коснулась ни одного — отказ.
    pub(crate) fn trim_clips_to(
        &mut self,
        clips: &[ClipId],
        edge: ClipEdge,
        at: Time,
        gap: GapPolicy,
        links: LinkPolicy,
    ) -> Result<(), ClipOpError> {
        let transitions = self.remembered_transitions();
        let mut freed = Vec::new();
        for clip in self.with_partners(clips, links) {
            let track = self.editable_track_of(clip)?;
            let before = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?.timeline();
            if at <= before.start() || at >= before.end() {
                continue;
            }
            self.trim_clip(clip, edge, at)?;
            let range = match edge {
                ClipEdge::Start => TimeRange::assume(before.start(), at),
                ClipEdge::End => TimeRange::assume(at, before.end()),
            };
            freed.push(Freed { track, range });
        }
        if freed.is_empty() {
            return Err(ClipOpError::SplitPointOutsideClip);
        }
        self.close_freed(&freed, gap, links)?;
        self.revive_transitions(&transitions);
        Ok(())
    }

    /// Вырезает отрезок времени на всех незаблокированных дорожках и отдаёт исчезнувшие клипы.
    ///
    /// Смыкаются все дорожки сразу на одну и ту же длину: картинка, звук и титры не разъезжаются.
    /// Если пара затронутого клипа лежит на запертой дорожке, правка отклоняется целиком.
    ///
    /// Дорожки `spared` играют дальше как ни в чём не бывало: это музыка под речью. Дорожка,
    /// чьи клипы связаны с остальным монтажом, пощады не получает: пара разошлась бы.
    ///
    /// Если до края какого-то клипа осталось меньше кадра, вырезается и этот остаток.
    pub(crate) fn remove_range(
        &mut self,
        range: TimeRange,
        gap: GapPolicy,
        spared: &[TrackId],
        knowledge: &Knowledge,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let transitions = self.remembered_transitions();
        let spared = self.unattached_tracks(spared);
        let range = self.without_scraps(range, &spared);
        // Субтитры не режутся пополам, а теряют вырезанные слова.
        let captions = match gap {
            GapPolicy::Keep => ShortenedCaptions::default(),
            GapPolicy::CloseOnMainTrack | GapPolicy::Close => {
                self.shorten_captions(range, &spared, knowledge)?
            }
        };
        let is_free = |project: &Self, fits: &dyn Fn(&Clip) -> bool| {
            let fits = |clip: &Clip| fits(clip) && !captions.kept.contains(&clip.id());
            project.free_clips(&spared, fits)
        };
        for at in [range.start(), range.end()] {
            let crossing = is_free(self, &|clip| clip.start() < at && at < clip.end());
            if !crossing.is_empty() {
                self.split_anywhere(&crossing, at, LinkPolicy::PreserveLinks)?;
            }
        }
        let inside = is_free(self, &|clip| {
            clip.start() >= range.start() && clip.end() <= range.end()
        });
        let shift = -range.duration().ticks();
        let shifts: HashMap<ClipId, i64> = match gap {
            GapPolicy::Keep => HashMap::new(),
            GapPolicy::CloseOnMainTrack | GapPolicy::Close => {
                is_free(self, &|clip| clip.start() >= range.end())
                    .into_iter()
                    .map(|clip| (clip, shift))
                    .collect()
            }
        };
        if inside.is_empty() && shifts.is_empty() && captions.kept.is_empty() {
            return Err(ClipOpError::NothingInRange);
        }
        let mut affected = inside.iter().chain(shifts.keys());
        if affected.any(|clip| self.has_locked_partner(*clip)) {
            return Err(ClipOpError::LinkedTrackLocked);
        }
        for clip in &inside {
            self.delete_clip(*clip, knowledge)?;
        }
        self.shift_clips(&shifts)?;
        self.revive_transitions(&transitions);
        Ok(inside.into_iter().chain(captions.gone).collect())
    }

    /// Вырезает сразу много отрезков. Они идут по порядку и друг на друга не заходят, а места
    /// указаны на монтаже до правки.
    pub(crate) fn remove_ranges(
        &mut self,
        ranges: &[TimeRange],
        gap: GapPolicy,
        spared: &[TrackId],
        knowledge: &Knowledge,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        debug_assert!(ranges.is_sorted_by(|one, next| one.end() <= next.start()));
        let ranges = merged(ranges, self.settings.frame_rate().frame_duration());
        let mut gone = Vec::new();
        // С конца: вырезанное не сдвигает того, что ещё предстоит вырезать.
        for range in ranges.iter().rev() {
            gone.extend(self.remove_range(*range, gap, spared, knowledge)?);
        }
        Ok(gone)
    }

    /// Раздвигает отрезок до краёв клипов, до которых меньше кадра. Ускоренный клип кончается между
    /// кадрами, и вырез по сетке оставлял бы от него клочок: на экране это вспышка в один кадр.
    fn without_scraps(&self, range: TimeRange, spared: &[TrackId]) -> TimeRange {
        let frame = self.settings.frame_rate().frame_duration();
        let tracks = self.tracks().iter();
        let tracks = tracks.filter(|track| !track.locked() && !spared.contains(&track.id()));
        let spans: Vec<TimeRange> = tracks
            .flat_map(|track| track.clips())
            .map(Clip::timeline)
            .collect();
        let (mut start, mut end) = (range.start(), range.end());
        loop {
            // Новый край может срезать клип другой дорожки, тоже почти до конца.
            let is_scrap =
                |from: Time, to: Time| from < to && to.ticks() - from.ticks() < frame.ticks();
            let head = spans.iter().filter(|span| span.end() > start);
            let head = head.map(|span| span.start());
            let head = head.filter(|edge| is_scrap(*edge, start)).min();
            let tail = spans.iter().filter(|span| span.start() < end);
            let tail = tail.map(|span| span.end());
            let tail = tail.filter(|edge| is_scrap(end, *edge)).max();
            if head.is_none() && tail.is_none() {
                return TimeRange::assume(start, end);
            }
            start = head.unwrap_or(start);
            end = tail.unwrap_or(end);
        }
    }

    pub(super) fn has_locked_partner(&self, clip: ClipId) -> bool {
        self.linked_partners(clip)
            .into_iter()
            .filter_map(|partner| self.track_of_clip(partner))
            .any(super::Track::locked)
    }

    /// Клипы незаблокированных дорожек, подходящие под условие. Дорожки `spared` не в счёт.
    pub(super) fn free_clips(
        &self,
        spared: &[TrackId],
        fits: impl Fn(&Clip) -> bool,
    ) -> Vec<ClipId> {
        self.tracks()
            .iter()
            .filter(|track| !track.locked() && !spared.contains(&track.id()))
            .flat_map(|track| track.clips())
            .filter(|clip| fits(clip))
            .map(Clip::id)
            .collect()
    }

    /// Пустое место дорожки вокруг точки: между двумя клипами или перед первым.
    /// После последнего клипа дыры нет — там просто конец дорожки.
    pub fn gap_at(&self, track: TrackId, at: Time) -> Option<TimeRange> {
        let clips = self.track(track)?.clips();
        if clips.iter().any(|clip| clip.timeline().contains(at)) {
            return None;
        }
        let end = clips.iter().map(Clip::start).filter(|start| *start > at);
        let start = clips.iter().map(Clip::end).filter(|end| *end <= at);
        TimeRange::new(start.max().unwrap_or(Time::ZERO), end.min()?).ok()
    }

    /// Смыкает дыру вокруг точки: всё, что стоит на дорожке правее, подъезжает к ней.
    pub(crate) fn close_gap(
        &mut self,
        track: TrackId,
        at: Time,
        links: LinkPolicy,
    ) -> Result<(), ClipOpError> {
        if self
            .track(track)
            .ok_or(ClipOpError::TrackNotFound)?
            .locked()
        {
            return Err(ClipOpError::TrackLocked);
        }
        let range = self.gap_at(track, at).ok_or(ClipOpError::NoGapHere)?;
        let transitions = self.remembered_transitions();
        self.close_freed(&[Freed { track, range }], GapPolicy::Close, links)?;
        self.revive_transitions(&transitions);
        Ok(())
    }

    /// Возвращает переходы, пропавшие посреди многошаговой правки.
    ///
    /// Пока клипы переезжают по одному, склейка между ними на миг расходится и переход
    /// исчезает, хотя в конце правки оба клипа снова стоят встык.
    pub(crate) fn revive_transitions(&mut self, before: &[Transition]) {
        for transition in before {
            if !self
                .transitions()
                .iter()
                .any(|kept| kept.id() == transition.id())
            {
                self.transitions_mut().push(transition.clone());
            }
        }
        self.remove_invalid_transitions();
        if !self.transitions().is_sorted_by_key(Transition::id) {
            self.transitions_mut().sort_by_key(Transition::id);
        }
    }

    /// Переходы, какими они стоят до многошаговой правки: их сверят с тем, что от неё останется.
    pub(crate) fn remembered_transitions(&self) -> Shared<Vec<Transition>> {
        self.montage.transitions.clone()
    }

    /// Клипы вместе с их парами, каждый по одному разу; без связи — ровно те, что названы.
    pub fn with_partners(&self, clips: &[ClipId], links: LinkPolicy) -> Vec<ClipId> {
        let named = self.with_members(clips);
        if links == LinkPolicy::IgnoreLinks {
            return named;
        }
        // Выделяют и тысячи клипов, а рамка спрашивает каждый кадр: монтаж обходят дважды, а не для каждого клипа заново.
        let every = || self.tracks().iter().flat_map(Track::clips);
        let asked: HashSet<_> = named.iter().collect();
        let group_of: HashMap<ClipId, LinkGroupId> = every()
            .filter_map(|clip| Some((clip.id(), clip.link()?)))
            .filter(|(clip, _)| asked.contains(clip))
            .collect();
        let mut pairs: HashMap<LinkGroupId, Vec<ClipId>> = HashMap::new();
        for group in group_of.values() {
            pairs.insert(*group, Vec::new());
        }
        for clip in every() {
            if let Some(pair) = clip.link().and_then(|group| pairs.get_mut(&group)) {
                pair.push(clip.id());
            }
        }
        let mut known = HashSet::with_capacity(named.len());
        let mut all = Vec::with_capacity(named.len());
        for clip in named {
            let partners = group_of.get(&clip).and_then(|group| pairs.get(group));
            let partners = partners.into_iter().flatten().copied();
            all.extend(
                std::iter::once(clip)
                    .chain(partners)
                    .filter(|id| known.insert(*id)),
            );
        }
        all
    }

    pub(super) fn editable_track_of(&self, clip: ClipId) -> Result<TrackId, ClipOpError> {
        let track = self.track_of_clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        if track.locked() {
            return Err(ClipOpError::TrackLocked);
        }
        Ok(track.id())
    }

    fn close_freed(
        &mut self,
        freed: &[Freed],
        gap: GapPolicy,
        links: LinkPolicy,
    ) -> Result<(), ClipOpError> {
        let closing: Vec<Freed> = freed
            .iter()
            .filter(|freed| match gap {
                GapPolicy::Keep => false,
                GapPolicy::CloseOnMainTrack => self.is_main_track(freed.track),
                GapPolicy::Close => true,
            })
            .copied()
            .collect();
        let shifts = self.closing_shifts(&closing, links);
        self.shift_clips(&shifts)
    }

    /// На сколько тиков сдвинется каждый клип; сдвиг влево отрицательный. Связанные клипы едут вместе — на больший из
    /// своих сдвигов, иначе картинка разошлась бы со звуком.
    fn closing_shifts(&self, freed: &[Freed], links: LinkPolicy) -> HashMap<ClipId, i64> {
        let mut shifts: HashMap<ClipId, i64> = HashMap::new();
        for track in self.tracks() {
            let gaps = empty_parts(
                freed
                    .iter()
                    .filter(|freed| freed.track == track.id())
                    .map(|freed| freed.range),
                track.clips(),
            );
            for clip in track.clips() {
                let shift: i64 = gaps
                    .iter()
                    .filter(|gap| gap.end() <= clip.start())
                    .map(|gap| gap.duration().ticks())
                    .sum();
                if shift > 0 {
                    shifts.insert(clip.id(), shift);
                }
            }
        }
        if links == LinkPolicy::PreserveLinks {
            for (clip, shift) in shifts.clone() {
                for partner in self.linked_partners(clip) {
                    let together = shifts.entry(partner).or_default();
                    *together = shift.max(*together);
                }
            }
        }
        shifts.values_mut().for_each(|shift| *shift = -*shift);
        shifts
    }

    /// Сдвигает клипы разом (вправо — положительный сдвиг): промежуточных состояний с
    /// наездами не возникает.
    pub(super) fn shift_clips(&mut self, shifts: &HashMap<ClipId, i64>) -> Result<(), ClipOpError> {
        let main = self.main_track();
        for track in self.tracks_mut() {
            let locked = track.locked;
            let mut changed = false;
            for clip in &mut track.clips {
                let Some(shift) = shifts.get(&clip.id()) else {
                    continue;
                };
                if locked {
                    return Err(ClipOpError::LinkedTrackLocked);
                }
                let start = Time::from_ticks(clip.start().ticks() + shift);
                if start.is_negative() {
                    return Err(ClipOpError::NegativeTimelineStart);
                }
                let end = Time::from_ticks(clip.end().ticks() + shift);
                clip.set_geometry(TimeRange::assume(start, end), clip.source_start());
                changed = true;
            }
            if !changed {
                continue;
            }
            track.reorder_after_clip_geometry_change();
            // Наложение запрещено только на главной дорожке, как и при перетаскивании.
            if main == Some(track.id)
                && let Some(pair) = track
                    .clips
                    .windows(2)
                    .find(|pair| pair[0].end() > pair[1].start())
            {
                return Err(ClipOpError::SpotTaken { by: pair[0].id() });
            }
        }
        Ok(())
    }
}

/// Части освобождённого времени, где после правки действительно пусто: без повторов и без
/// мест, занятых другими клипами той же дорожки.
/// Те же отрезки, но без промежутков короче кадра: оставленное между двумя вырезами иначе само стало бы
/// клочком.
fn merged(ranges: &[TimeRange], frame: Time) -> Vec<TimeRange> {
    let mut merged: Vec<TimeRange> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start().ticks() - last.end().ticks() < frame.ticks() => {
                *last = TimeRange::assume(last.start(), range.end());
            }
            _ => merged.push(*range),
        }
    }
    merged
}

fn empty_parts(freed: impl Iterator<Item = TimeRange>, clips: &[Clip]) -> Vec<TimeRange> {
    let mut parts: Vec<TimeRange> = Vec::new();
    let mut sorted: Vec<TimeRange> = freed.collect();
    sorted.sort_by_key(|range| range.start());
    for range in sorted {
        // Время до конца предыдущей части уже учтено.
        let mut from = parts
            .last()
            .map_or(range.start(), |last| last.end().max(range.start()));
        for clip in clips {
            if clip.end() <= from || clip.start() >= range.end() {
                continue;
            }
            parts.extend(TimeRange::new(from, clip.start()).ok());
            from = clip.end();
        }
        parts.extend(TimeRange::new(from, range.end()).ok());
    }
    parts
}

#[cfg(test)]
#[path = "operations_tests.rs"]
mod tests;
